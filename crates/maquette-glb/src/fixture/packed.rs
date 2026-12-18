//! A model whose positions and indices are meshopt compressed, with a
//! fallback buffer as gltfpack writes it: what Tripo Studio delivers, in
//! small. The streams were made with the meshoptimizer encoder.

use serde_json::json;

use crate::meshopt::write_glb;

/// encodeGltfBuffer(grid positions(4 x 4), 16, 12, "ATTRIBUTES")
const GLB_POSITIONS: &str = "\
    a00000010fcfcfcfff8080ff8080ff8080ff800130f0f0f07e7d7e7d7e7d7e0000010000c0c0ff800100c000007e0100\
    33f3f36565cc6565cccb67010033f3f36765ce6765cecd6501003fffff67ff9ace98ff9a31cdff9a010038f2f87a7b7c\
    7d7c0000000000000000000000000000000000000000000000000000000000000000";

/// encodeGltfBuffer(grid(3) as u16, 54, 2, "TRIANGLES")
const GLB_INDICES: &str = "\
    e1fe0dfe13fe12bf0daf029e019f0d9f029e010f0af304f20204040404007687566778a9866589689801690000";

fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text
        .bytes()
        .filter(u8::is_ascii_hexdigit)
        .map(|b| match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            _ => b - b'A' + 10,
        })
        .collect();
    digits.chunks(2).map(|p| (p[0] << 4) | p[1]).collect()
}

const POSITION_BYTES: usize = 16 * 12;
const INDEX_BYTES: usize = 54 * 2;

/// The compressed model: view 0 positions, view 1 indices, view 2 a plain
/// eight byte view. `ext` is the extension name, `source` the buffer the
/// compressed views read from.
pub(crate) fn packed_model(ext: &str, source: usize) -> Vec<u8> {
    let positions = hex(GLB_POSITIONS);
    let indices = hex(GLB_INDICES);
    let mut bin = positions.clone();
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let index_at = bin.len();
    bin.extend_from_slice(&indices);
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let plain_at = bin.len();
    bin.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);

    let max = [1.5, 1.5, 0.9];
    let root = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": [ext, "KHR_materials_unlit"],
        "extensionsRequired": [ext],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1 }] }],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 16, "type": "VEC3",
              "min": [0.0, 0.0, 0.0], "max": max },
            { "bufferView": 1, "componentType": 5123, "count": 54, "type": "SCALAR" },
        ],
        "buffers": [
            { "byteLength": bin.len() },
            { "byteLength": POSITION_BYTES + INDEX_BYTES, "extensions": { ext: { "fallback": true } } },
        ],
        "bufferViews": [
            { "buffer": 1, "byteOffset": 0, "byteLength": POSITION_BYTES, "byteStride": 12,
              "target": 34962,
              "extensions": { ext: { "buffer": source, "byteOffset": 0, "byteLength": positions.len(),
                  "byteStride": 12, "count": 16, "mode": "ATTRIBUTES", "filter": "NONE" } } },
            { "buffer": 1, "byteOffset": POSITION_BYTES, "byteLength": INDEX_BYTES, "target": 34963,
              "extensions": { ext: { "buffer": source, "byteOffset": index_at, "byteLength": indices.len(),
                  "byteStride": 2, "count": 54, "mode": "TRIANGLES" } } },
            { "buffer": 0, "byteOffset": plain_at, "byteLength": 8 },
        ],
    });
    write_glb(&root, &bin)
}

/// A 4 by 4 grid of 16 vertices and 18 triangles, compressed with
/// `EXT_meshopt_compression`, which the inbox analysis reads only once it
/// is unpacked.
pub fn meshopt_packed() -> Vec<u8> {
    packed_model("EXT_meshopt_compression", 0)
}
