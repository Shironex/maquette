//! Rewrites a meshopt compressed GLB as a plain one: every compressed
//! buffer view is decoded into a new binary chunk, the extension is taken
//! off the view and both extension names leave the extension lists.

use std::fmt;

use serde_json::{Map, Value};

use super::{DecodeError, Filter, Mode, decode_gltf_buffer};

/// The most data an unpacked model may hold, over every buffer view
/// together. A view's element count and size come from the file, and the
/// vertex codec can expand about a thousand to one, so a few kilobytes of
/// input could ask for gigabytes: the sum of what the views will decode to
/// is checked before each view is decoded, and the model is refused when
/// it passes this. Real models are far smaller (a million triangles is
/// tens of megabytes), and the limit keeps the unpacking, which holds the
/// file, the decoded data and the rewritten file at once, in a few GiB.
pub const MAX_UNPACKED: usize = 512 << 20;
/// How many bytes a view's own `byteLength` may promise beyond what its
/// elements decode to (alignment padding).
const LENGTH_SLACK: usize = 16;
const EXTENSIONS: [&str; 2] = ["EXT_meshopt_compression", "KHR_meshopt_compression"];
const JSON_CHUNK: u32 = 0x4E4F_534A;
const BIN_CHUNK: u32 = 0x004E_4942;

/// Why a GLB could not be unpacked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnpackError {
    /// The bytes are not a GLB container.
    NotGlb(&'static str),
    /// The JSON chunk is not JSON.
    Json(String),
    /// A buffer view keeps its data outside the file.
    External { view: usize },
    /// A buffer view uses a mode or a filter this decoder does not know.
    Unsupported { view: usize, what: String },
    /// A buffer view or its compression settings are not well formed.
    Invalid { view: usize, reason: &'static str },
    /// The compressed data of a buffer view is broken.
    Decode { view: usize, error: DecodeError },
    /// The unpacked model is larger than the `limit` it was unpacked under
    /// ([`MAX_UNPACKED`] by default) or than a GLB can be.
    TooLarge { limit: usize },
}

impl fmt::Display for UnpackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotGlb(why) => write!(f, "This is not a GLB model: {why}."),
            Self::Json(e) => write!(f, "The model's description is not valid JSON ({e})."),
            Self::External { view } => write!(
                f,
                "Buffer view {view} keeps its data in a separate file, and only models with all data inside the GLB can be unpacked."
            ),
            Self::Unsupported { view, what } => {
                write!(
                    f,
                    "Buffer view {view} uses {what}, which cannot be unpacked."
                )
            }
            Self::Invalid { view, reason } => {
                write!(f, "Buffer view {view} is not well formed: {reason}.")
            }
            Self::Decode { view, error } => {
                write!(f, "Buffer view {view} could not be decompressed: {error}.")
            }
            Self::TooLarge { limit } => write!(
                f,
                "The unpacked model would be larger than Maquette unpacks here ({} MiB) or a GLB file can be.",
                limit >> 20
            ),
        }
    }
}

impl std::error::Error for UnpackError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Decode { error, .. } => Some(error),
            _ => None,
        }
    }
}

/// The parts of a GLB container.
struct Container<'a> {
    json: &'a [u8],
    bin: Option<&'a [u8]>,
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Splits a GLB into its JSON chunk and its first binary chunk.
fn parse(bytes: &[u8]) -> Result<Container<'_>, UnpackError> {
    if bytes.get(..4) != Some(b"glTF") {
        return Err(UnpackError::NotGlb("the glTF header is missing"));
    }
    if read_u32(bytes, 4) != Some(2) {
        return Err(UnpackError::NotGlb("only GLB version 2 is supported"));
    }
    let total = read_u32(bytes, 8)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| (12..=bytes.len()).contains(n))
        .ok_or(UnpackError::NotGlb("the file is shorter than it says"))?;
    let mut json = None;
    let mut bin = None;
    let mut pos = 12;
    while pos + 8 <= total {
        let len = read_u32(bytes, pos).and_then(|n| usize::try_from(n).ok());
        let kind = read_u32(bytes, pos + 4);
        let (Some(len), Some(kind)) = (len, kind) else {
            break;
        };
        let end = (pos + 8)
            .checked_add(len)
            .filter(|end| *end <= total)
            .ok_or(UnpackError::NotGlb("a chunk runs past the end of the file"))?;
        let data = &bytes[pos + 8..end];
        match kind {
            JSON_CHUNK if json.is_none() => json = Some(data),
            BIN_CHUNK if bin.is_none() && json.is_some() => bin = Some(data),
            _ if json.is_none() => {
                return Err(UnpackError::NotGlb("the first chunk is not JSON"));
            }
            _ => {}
        }
        pos = end;
    }
    let json = json.ok_or(UnpackError::NotGlb("there is no JSON chunk"))?;
    Ok(Container { json, bin })
}

/// Writes a GLB: the JSON padded with spaces, the binary chunk (left out
/// when empty) padded with zeros.
fn write(root: &Value, bin: &[u8]) -> Result<Vec<u8>, UnpackError> {
    let mut json = serde_json::to_vec(root).map_err(|e| UnpackError::Json(e.to_string()))?;
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let bin_chunk = if bin.is_empty() { 0 } else { 8 + bin.len() };
    let total = 12 + 8 + json.len() + bin_chunk;
    let word = |n: usize| {
        u32::try_from(n).map_err(|_| UnpackError::TooLarge {
            limit: u32::MAX as usize,
        })
    };
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&word(total)?.to_le_bytes());
    out.extend_from_slice(&word(json.len())?.to_le_bytes());
    out.extend_from_slice(&JSON_CHUNK.to_le_bytes());
    out.extend_from_slice(&json);
    if !bin.is_empty() {
        out.extend_from_slice(&word(bin.len())?.to_le_bytes());
        out.extend_from_slice(&BIN_CHUNK.to_le_bytes());
        out.extend_from_slice(bin);
    }
    Ok(out)
}

/// A whole number property, `None` when missing or not one.
fn uint(object: &Value, key: &str) -> Option<usize> {
    object
        .get(key)?
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
}

/// The meshopt settings of a buffer view, with the extension's name.
fn view_extension(view: &Value) -> Option<&Value> {
    let extensions = view.get("extensions")?;
    EXTENSIONS.iter().find_map(|name| extensions.get(*name))
}

fn names_meshopt(list: Option<&Value>) -> bool {
    list.and_then(Value::as_array).is_some_and(|names| {
        names
            .iter()
            .any(|n| n.as_str().is_some_and(|n| EXTENSIONS.contains(&n)))
    })
}

fn uses_meshopt(root: &Value) -> bool {
    names_meshopt(root.get("extensionsUsed"))
        || names_meshopt(root.get("extensionsRequired"))
        || root
            .get("bufferViews")
            .and_then(Value::as_array)
            .is_some_and(|views| views.iter().any(|v| view_extension(v).is_some()))
}

/// Decodes the compressed data a view's extension object describes, when
/// what it decodes to fits in `room` bytes.
fn decode_view(
    index: usize,
    ext: &Value,
    bin: Option<&[u8]>,
    room: usize,
    limit: usize,
) -> Result<Vec<u8>, UnpackError> {
    let invalid = |reason| UnpackError::Invalid {
        view: index,
        reason,
    };
    if uint(ext, "buffer") != Some(0) {
        return Err(UnpackError::External { view: index });
    }
    let bin = bin.ok_or(UnpackError::External { view: index })?;
    let offset = ext
        .get("byteOffset")
        .map_or(Some(0), |_| uint(ext, "byteOffset"));
    let offset = offset.ok_or(invalid("the byte offset is not a number"))?;
    let length = uint(ext, "byteLength").ok_or(invalid("the compressed length is missing"))?;
    let stride = uint(ext, "byteStride").ok_or(invalid("the element size is missing"))?;
    let count = uint(ext, "count").ok_or(invalid("the element count is missing"))?;
    let name = |key: &str| ext.get(key).and_then(Value::as_str);
    let mode_name = name("mode").ok_or(invalid("the mode is missing"))?;
    let mode = Mode::from_name(mode_name).ok_or_else(|| UnpackError::Unsupported {
        view: index,
        what: format!("the mode {mode_name}"),
    })?;
    let filter_name = name("filter").unwrap_or("NONE");
    let filter = Filter::from_name(filter_name).ok_or_else(|| UnpackError::Unsupported {
        view: index,
        what: format!("the filter {filter_name}"),
    })?;
    let source = offset
        .checked_add(length)
        .and_then(|end| bin.get(offset..end))
        .ok_or(invalid("the compressed data runs past the end of the file"))?;
    // Refused before decoding, which allocates what it decodes to.
    let size = count.checked_mul(stride).ok_or(UnpackError::Decode {
        view: index,
        error: DecodeError::BadCount(count),
    })?;
    if size > room {
        return Err(UnpackError::TooLarge { limit });
    }
    decode_gltf_buffer(source, count, stride, mode, filter)
        .map_err(|error| UnpackError::Decode { view: index, error })
}

/// The bytes of a plain view, which must live in the GLB's own buffer and
/// fit in `room` bytes.
fn plain_view(
    index: usize,
    view: &Value,
    bin: Option<&[u8]>,
    room: usize,
    limit: usize,
) -> Result<Vec<u8>, UnpackError> {
    let invalid = |reason| UnpackError::Invalid {
        view: index,
        reason,
    };
    if uint(view, "buffer") != Some(0) {
        return Err(UnpackError::External { view: index });
    }
    let bin = bin.ok_or(UnpackError::External { view: index })?;
    let offset = view
        .get("byteOffset")
        .map_or(Some(0), |_| uint(view, "byteOffset"));
    let offset = offset.ok_or(invalid("the byte offset is not a number"))?;
    let length = uint(view, "byteLength").ok_or(invalid("the length is missing"))?;
    let data = offset
        .checked_add(length)
        .and_then(|end| bin.get(offset..end))
        .ok_or(invalid("the data runs past the end of the file"))?;
    if data.len() > room {
        return Err(UnpackError::TooLarge { limit });
    }
    Ok(data.to_vec())
}

/// Removes both meshopt names from `extensionsUsed` and
/// `extensionsRequired`, and an array that becomes empty.
fn strip_names(root: &mut Map<String, Value>) {
    for key in ["extensionsUsed", "extensionsRequired"] {
        let Some(list) = root.get_mut(key).and_then(Value::as_array_mut) else {
            continue;
        };
        list.retain(|n| !n.as_str().is_some_and(|n| EXTENSIONS.contains(&n)));
        if list.is_empty() {
            root.remove(key);
        }
    }
}

/// Takes the meshopt extension objects off a view, and `extensions` when
/// nothing else is left in it.
fn strip_view(view: &mut Value) {
    let Some(map) = view.as_object_mut() else {
        return;
    };
    let emptied = map
        .get_mut("extensions")
        .and_then(Value::as_object_mut)
        .is_some_and(|ext| {
            for name in EXTENSIONS {
                ext.remove(name);
            }
            ext.is_empty()
        });
    if emptied {
        map.remove("extensions");
    }
}

/// Turns a meshopt compressed GLB into a plain GLB.
///
/// Returns `Ok(None)` when the model uses neither `EXT_meshopt_compression`
/// nor `KHR_meshopt_compression`, so the file can be used as it is.
///
/// # Errors
///
/// Fails when the bytes are not a GLB, when a compressed view lives in an
/// outside file, when a mode or filter is unknown or when the compressed
/// data is broken.
pub fn unpack_glb(bytes: &[u8]) -> Result<Option<Vec<u8>>, UnpackError> {
    unpack_within(bytes, MAX_UNPACKED)
}

/// [`unpack_glb`] with the limit on the unpacked data given, for the tests.
pub(crate) fn unpack_within(bytes: &[u8], limit: usize) -> Result<Option<Vec<u8>>, UnpackError> {
    let container = parse(bytes)?;
    // Writers pad the JSON chunk with spaces, some with zero bytes.
    let json = container.json;
    let json = &json[..json
        .iter()
        .rposition(|b| !matches!(b, b' ' | 0))
        .map_or(0, |i| i + 1)];
    let mut root: Value =
        serde_json::from_slice(json).map_err(|e| UnpackError::Json(e.to_string()))?;
    if !uses_meshopt(&root) {
        return Ok(None);
    }
    // Buffer 0 is the GLB's own chunk only when it names no file.
    let own = container.bin.filter(|_| {
        root.pointer("/buffers/0")
            .is_some_and(|b| b.get("uri").is_none())
    });

    let mut bin = Vec::new();
    if let Some(views) = root.get_mut("bufferViews").and_then(Value::as_array_mut) {
        for (index, view) in views.iter_mut().enumerate() {
            while !bin.len().is_multiple_of(4) {
                bin.push(0);
            }
            // What the views before this one hold, with room for the
            // padding that follows what this one promises.
            let room = limit.saturating_sub(bin.len().saturating_add(LENGTH_SLACK));
            let data = match view_extension(view) {
                Some(ext) => decode_view(index, ext, own, room, limit)?,
                None => plain_view(index, view, own, room, limit)?,
            };
            let declared = uint(view, "byteLength").unwrap_or(0);
            let (offset, mut length) = (bin.len(), data.len());
            bin.extend_from_slice(&data);
            // A view may promise a little more than it decoded to (padding):
            // keep its size. A bigger promise is not trusted, since it would
            // make Maquette allocate whatever the file says.
            if declared > length && view_extension(view).is_some() {
                if declared - length > LENGTH_SLACK {
                    return Err(UnpackError::Invalid {
                        view: index,
                        reason: "the view's length is more than its elements need",
                    });
                }
                bin.resize(offset + declared, 0);
                length = declared;
            }
            strip_view(view);
            if let Some(map) = view.as_object_mut() {
                map.insert("buffer".into(), 0.into());
                map.insert("byteOffset".into(), offset.into());
                map.insert("byteLength".into(), length.into());
            }
        }
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    if let Some(map) = root.as_object_mut() {
        strip_names(map);
        if bin.is_empty() {
            map.remove("buffers");
        } else {
            map.insert(
                "buffers".into(),
                serde_json::json!([{ "byteLength": bin.len() }]),
            );
        }
    }
    write(&root, &bin).map(Some)
}

/// Writes a GLB from a JSON document and a binary chunk, for the fixtures.
pub(crate) fn write_glb(root: &Value, bin: &[u8]) -> Vec<u8> {
    write(root, bin).unwrap_or_default()
}
