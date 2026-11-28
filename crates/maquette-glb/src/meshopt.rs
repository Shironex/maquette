//! A pure Rust decoder for glTF meshopt compression
//! (`EXT_meshopt_compression` and `KHR_meshopt_compression`), and a GLB
//! rewriter that turns a compressed model into a plain one, so the GLB
//! checks can read the geometry that Tripo Studio delivers.
//!
//! The decoder follows the reference implementation: the vertex codec
//! (versions 0 and 1), the index codec (triangle lists) and the index
//! sequence codec, with the five filters. It never panics: every malformed
//! stream is a [`DecodeError`]. Sizes that come from the file are checked
//! before anything is allocated, and a rewritten GLB may not unpack to more
//! than [`MAX_UNPACKED`] bytes over all its views.

mod filters;
mod glb;
mod index;
mod vertex;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod vectors;
#[cfg(test)]
mod vectors_filters;

use std::fmt;

#[cfg(test)]
pub(crate) use glb::unpack_within;
pub(crate) use glb::write_glb;
pub use glb::{MAX_UNPACKED, UnpackError, unpack_glb};

/// The largest decoded buffer, in bytes, that the decoder will allocate.
const MAX_OUTPUT: usize = 1 << 30;

/// How the elements of a compressed buffer view are coded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Vertex attributes (the vertex codec).
    Attributes,
    /// Triangle list indices (the index codec).
    Triangles,
    /// Any other index list (the index sequence codec).
    Indices,
}

impl Mode {
    /// The glTF name of the mode, `None` for an unknown one.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "ATTRIBUTES" => Some(Self::Attributes),
            "TRIANGLES" => Some(Self::Triangles),
            "INDICES" => Some(Self::Indices),
            _ => None,
        }
    }
}

/// The filter applied to decoded vertex data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    None,
    Octahedral,
    Quaternion,
    Exponential,
    Color,
}

impl Filter {
    /// The glTF name of the filter, `None` for an unknown one.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "NONE" => Some(Self::None),
            "OCTAHEDRAL" => Some(Self::Octahedral),
            "QUATERNION" => Some(Self::Quaternion),
            "EXPONENTIAL" => Some(Self::Exponential),
            "COLOR" => Some(Self::Color),
            _ => None,
        }
    }
}

/// Why a compressed buffer could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// The stream starts with a byte that is no known header.
    BadHeader(u8),
    /// The stream ends before the data it promises.
    Truncated,
    /// The stream holds more or less data than its elements need.
    BadLength,
    /// The element size is not valid for the codec or the filter.
    BadStride(usize),
    /// The element count does not fit the codec (a triangle list must be a
    /// multiple of three) or is too large to decode.
    BadCount(usize),
    /// A vertex channel uses a mode that does not exist.
    BadChannel,
    /// A variable length number in an index stream is too long.
    BadNumber,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadHeader(b) => write!(
                f,
                "the compressed data starts with an unknown header byte ({b:#04x})"
            ),
            Self::Truncated => f.write_str("the compressed data ends too early"),
            Self::BadLength => f.write_str("the compressed data does not end where it should"),
            Self::BadStride(s) => write!(
                f,
                "an element size of {s} bytes does not fit this compression"
            ),
            Self::BadCount(c) => write!(f, "{c} elements do not fit this compression"),
            Self::BadChannel => {
                f.write_str("the compressed data uses an unknown vertex channel mode")
            }
            Self::BadNumber => f.write_str("the compressed data holds a number that is too long"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// The output size of `count` elements of `stride` bytes, within the limit.
fn output_size(count: usize, stride: usize) -> Result<usize, DecodeError> {
    count
        .checked_mul(stride)
        .filter(|n| *n <= MAX_OUTPUT)
        .ok_or(DecodeError::BadCount(count))
}

/// Decodes a vertex buffer of `count` elements of `stride` bytes (a
/// multiple of four, at most 256) and applies `filter`.
///
/// # Errors
///
/// Fails on a malformed stream, a bad stride or a filter that does not fit
/// the stride.
pub fn decode_vertex_buffer(
    source: &[u8],
    count: usize,
    stride: usize,
    filter: Filter,
) -> Result<Vec<u8>, DecodeError> {
    let mut out = vertex::decode(source, count, stride)?;
    filters::apply(&mut out, stride, filter)?;
    Ok(out)
}

/// Decodes a triangle list of `count` indices (a multiple of three) of
/// `stride` bytes each (2 or 4), as little endian integers.
///
/// # Errors
///
/// Fails on a malformed stream, a bad stride or a bad count.
pub fn decode_index_buffer(
    source: &[u8],
    count: usize,
    stride: usize,
) -> Result<Vec<u8>, DecodeError> {
    index::decode_triangles(source, count, stride)
}

/// Decodes an index sequence of `count` indices of `stride` bytes each (2
/// or 4), as little endian integers.
///
/// # Errors
///
/// Fails on a malformed stream or a bad stride.
pub fn decode_index_sequence(
    source: &[u8],
    count: usize,
    stride: usize,
) -> Result<Vec<u8>, DecodeError> {
    index::decode_sequence(source, count, stride)
}

/// Decodes one compressed buffer view the way its `mode` says. The filter
/// only applies to [`Mode::Attributes`].
///
/// # Errors
///
/// Fails on a malformed stream or on sizes that do not fit the mode.
pub fn decode_gltf_buffer(
    source: &[u8],
    count: usize,
    stride: usize,
    mode: Mode,
    filter: Filter,
) -> Result<Vec<u8>, DecodeError> {
    match mode {
        Mode::Attributes => decode_vertex_buffer(source, count, stride, filter),
        Mode::Triangles => decode_index_buffer(source, count, stride),
        Mode::Indices => decode_index_sequence(source, count, stride),
    }
}

/// Undoes the zigzag coding of a signed delta.
fn dezig(v: u32) -> i32 {
    let half = (v >> 1) as i32;
    if v & 1 != 0 { !half } else { half }
}

/// A forward cursor over a byte slice whose every read is checked.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }

    fn byte(&mut self) -> Result<u8, DecodeError> {
        let b = *self.data.get(self.pos).ok_or(DecodeError::Truncated)?;
        self.pos += 1;
        Ok(b)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        let end = self.pos.checked_add(n).ok_or(DecodeError::Truncated)?;
        let slice = self.data.get(self.pos..end).ok_or(DecodeError::Truncated)?;
        self.pos = end;
        Ok(slice)
    }

    /// A variable length (LEB128) number of at most five bytes.
    fn leb128(&mut self) -> Result<u32, DecodeError> {
        let mut n = 0u32;
        for shift in (0..35).step_by(7) {
            let b = self.byte()?;
            n |= u32::from(b & 0x7f).wrapping_shl(shift);
            if b < 0x80 {
                return Ok(n);
            }
        }
        Err(DecodeError::BadNumber)
    }

    /// Fails unless every byte was read.
    fn finish(&self) -> Result<(), DecodeError> {
        if self.pos == self.data.len() {
            Ok(())
        } else {
            Err(DecodeError::BadLength)
        }
    }
}
