//! GLB level tests: a model whose positions and indices are meshopt
//! compressed (with a fallback buffer, as gltfpack writes it) unpacks to a
//! plain model the `gltf` crate and the inbox analysis can read.

use std::path::Path;

use serde_json::{Value, json};

use super::hex;
use crate::analyse::analyse_bytes;
use crate::fixture;
use crate::meshopt::vectors_filters as f;
use crate::meshopt::write_glb;
use crate::meshopt::{UnpackError, unpack_glb};

/// `bytes` with the first `from` turned into `to` (the same length), so
/// the framing stays valid.
fn replace(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let at = bytes
        .windows(from.len())
        .position(|w| w == from.as_bytes())
        .expect("the text is in the file");
    let mut out = bytes.to_vec();
    out[at..at + to.len()].copy_from_slice(to.as_bytes());
    out
}

fn model(ext: &str, source: usize) -> Vec<u8> {
    fixture::packed_model(ext, source)
}

fn unpacked(ext: &str) -> Vec<u8> {
    unpack_glb(&model(ext, 0))
        .expect("unpacks")
        .expect("was compressed")
}

#[test]
fn an_unpacked_model_reads_back_the_same_geometry() {
    for ext in ["EXT_meshopt_compression", "KHR_meshopt_compression"] {
        let bytes = unpacked(ext);
        let gltf = gltf::Gltf::from_slice(&bytes).expect("a valid GLB");
        let blob = gltf.blob.as_deref();
        let primitive = gltf
            .document
            .meshes()
            .next()
            .and_then(|m| m.primitives().next())
            .expect("a primitive");
        let reader = primitive.reader(|b| match b.source() {
            gltf::buffer::Source::Bin => blob,
            gltf::buffer::Source::Uri(_) => None,
        });
        let positions: Vec<[f32; 3]> = reader.read_positions().expect("positions").collect();
        let expected: Vec<[f32; 3]> = (0..16u32)
            .map(|n| {
                let (i, j) = (n % 4, n / 4);
                [
                    (f64::from(i) * 0.5) as f32,
                    (f64::from(j) * 0.5) as f32,
                    (f64::from(i * j) * 0.1) as f32,
                ]
            })
            .collect();
        assert_eq!(positions, expected, "{ext}");
        let indices: Vec<u32> = reader.read_indices().expect("indices").into_u32().collect();
        let decoded = hex(f::GLB_INDICES_DECODED);
        let expected: Vec<u32> = decoded
            .chunks(2)
            .map(|c| u32::from(u16::from_le_bytes([c[0], c[1]])))
            .collect();
        assert_eq!(indices, expected, "{ext}");
        assert_eq!(indices.len(), 54);
        // The plain view came along unchanged.
        let view = gltf.document.views().nth(2).expect("view 2");
        let at = view.offset();
        assert_eq!(
            blob.map(|b| &b[at..at + view.length()]),
            Some(&[1u8, 2, 3, 4, 5, 6, 7, 8][..])
        );
    }
}

#[test]
fn an_unpacked_model_names_no_meshopt_extension_and_has_one_buffer() {
    let bytes = unpacked("EXT_meshopt_compression");
    let gltf = gltf::Gltf::from_slice(&bytes).expect("a valid GLB");
    let json: &Value = &serde_json::to_value(gltf.document.as_json()).expect("json");
    let text = json.to_string();
    assert!(!text.contains("meshopt"), "{text}");
    assert_eq!(
        gltf.document.extensions_used().collect::<Vec<_>>(),
        ["KHR_materials_unlit"]
    );
    assert_eq!(gltf.document.extensions_required().count(), 0);
    assert_eq!(gltf.document.buffers().len(), 1);
    assert!(
        gltf.document
            .views()
            .all(|v| v.buffer().index() == 0 && v.offset() % 4 == 0)
    );
    assert!(gltf.document.views().all(|v| v.extensions().is_none()));
    // Whole file framing: the declared length is the real one.
    assert_eq!(bytes.len() % 4, 0);
    assert_eq!(
        u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize,
        bytes.len()
    );
}

#[test]
fn the_analysis_reads_the_geometry_of_an_unpacked_model() {
    let compressed = model("EXT_meshopt_compression", 0);
    let before = analyse_bytes(&compressed, Path::new(".")).expect("analyses");
    assert!(!before.geometry_readable);
    assert!(before.islands.is_none());

    let plain = unpacked("EXT_meshopt_compression");
    let after = analyse_bytes(&plain, Path::new(".")).expect("analyses");
    assert!(after.geometry_readable);
    assert_eq!((after.triangles, after.vertices), (18, 16));
    assert!(after.islands.is_some(), "the island check ran");
    assert!(after.extensions.iter().all(|e| !e.contains("meshopt")));
}

#[test]
fn a_plain_model_is_left_as_it_is() {
    assert_eq!(unpack_glb(&fixture::clean_prop()), Ok(None));
    // And so is an unpacked one.
    assert_eq!(unpack_glb(&unpacked("KHR_meshopt_compression")), Ok(None));
}

#[test]
fn compressed_data_in_an_outside_file_is_an_error() {
    let err = unpack_glb(&model("EXT_meshopt_compression", 1)).expect_err("outside data");
    assert_eq!(err, UnpackError::External { view: 0 });
    assert!(err.to_string().contains("separate file"));
}

#[test]
fn a_plain_view_in_a_buffer_with_no_data_is_an_error() {
    // Point the plain view at the fallback buffer, which holds nothing.
    let bytes = replace(
        &model("EXT_meshopt_compression", 0),
        "\"buffer\":0,\"byteLength\":8",
        "\"buffer\":1,\"byteLength\":8",
    );
    assert_eq!(unpack_glb(&bytes), Err(UnpackError::External { view: 2 }));
}

#[test]
fn unknown_modes_and_filters_are_errors() {
    let bytes = model("EXT_meshopt_compression", 0);
    let mode = replace(&bytes, "ATTRIBUTES", "ATTRIBUTEZ");
    assert!(matches!(
        unpack_glb(&mode),
        Err(UnpackError::Unsupported { view: 0, .. })
    ));
    let filter = replace(&bytes, "\"NONE\"", "\"SPIN\"");
    assert!(matches!(
        unpack_glb(&filter),
        Err(UnpackError::Unsupported { view: 0, .. })
    ));
}

#[test]
fn broken_compressed_data_is_an_error_with_a_readable_message() {
    let mut bytes = model("EXT_meshopt_compression", 0);
    // Wreck the first compressed byte (the vertex stream's header), which
    // sits at the start of the binary chunk.
    let marker = bytes
        .windows(4)
        .position(|w| w == b"BIN\0")
        .expect("a binary chunk");
    bytes[marker + 4] = 0x00;
    let err = unpack_glb(&bytes).expect_err("broken data");
    assert!(
        matches!(err, UnpackError::Decode { view: 0, .. }),
        "{err:?}"
    );
    assert!(err.to_string().contains("could not be decompressed"));
}

#[test]
fn input_that_is_no_glb_is_an_error_and_never_a_panic() {
    assert!(unpack_glb(b"").is_err());
    assert!(unpack_glb(b"glTF").is_err());
    assert!(unpack_glb(b"not a model at all, just text").is_err());
    assert!(unpack_glb(&[0xff; 64]).is_err());
    // A header that promises more than the file holds.
    let mut huge = b"glTF".to_vec();
    huge.extend_from_slice(&2u32.to_le_bytes());
    huge.extend_from_slice(&u32::MAX.to_le_bytes());
    huge.extend_from_slice(&[0; 32]);
    assert!(unpack_glb(&huge).is_err());
    // A well framed file whose JSON chunk is not JSON.
    let framed = write_glb(&json!({}), &[]);
    let mut junk = framed.clone();
    for b in &mut junk[20..] {
        *b = b'x';
    }
    assert!(matches!(unpack_glb(&junk), Err(UnpackError::Json(_))));
}

#[test]
fn every_truncation_and_damaged_byte_of_a_model_is_handled() {
    let bytes = model("EXT_meshopt_compression", 0);
    for len in 0..bytes.len() {
        assert!(unpack_glb(&bytes[..len]).is_err(), "prefix of {len}");
    }
    for at in 0..bytes.len() {
        for flip in [0x01, 0x80, 0xff] {
            let mut damaged = bytes.clone();
            damaged[at] ^= flip;
            let _ = unpack_glb(&damaged);
        }
    }
}
