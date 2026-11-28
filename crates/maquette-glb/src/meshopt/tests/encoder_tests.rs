//! Models written by the reference encoders (gltfpack `-cc` and
//! glTF-Transform `meshopt`): a sphere of 30,012 triangles with positions,
//! normals, texture coordinates and indices compressed, positions
//! quantized and normals octahedral filtered. The decoder must unpack all
//! of them (never fall back), and the inbox checks must read the result.

use std::path::Path;

use crate::analyse::analyse_bytes;
use crate::meshopt::unpack_glb;

const GLTFPACK: &[u8] = include_bytes!("../../../tests/fixtures/sphere-gltfpack.glb");
const GLTF_TRANSFORM: &[u8] = include_bytes!("../../../tests/fixtures/sphere-gltf-transform.glb");

#[test]
fn a_model_from_a_reference_encoder_unpacks_fully_and_reads_back() {
    for (encoder, bytes) in [("gltfpack", GLTFPACK), ("glTF-Transform", GLTF_TRANSFORM)] {
        let plain = unpack_glb(bytes)
            .unwrap_or_else(|e| panic!("{encoder}: {e}"))
            .unwrap_or_else(|| panic!("{encoder}: not seen as compressed"));
        assert!(
            !String::from_utf8_lossy(&plain).contains("meshopt_compression"),
            "{encoder}: the extension is left in"
        );
        // (Not the crate's strict read: it lacks KHR_mesh_quantization.)
        gltf::Gltf::from_slice_without_validation(&plain)
            .unwrap_or_else(|e| panic!("{encoder}: {e}"));
        let report = analyse_bytes(&plain, Path::new(".")).expect("analyse");
        assert_eq!(
            (report.triangles, report.vertices),
            (30_012, 15_252),
            "{encoder}"
        );
        assert_eq!(report.max_texture, 32, "{encoder}");
        // The sphere has a radius of one metre, whatever the quantization.
        for (axis, size) in report.size.iter().enumerate() {
            assert!(
                (size - 2.0).abs() < 1e-3,
                "{encoder}: axis {axis} is {size}"
            );
        }
    }
}

/// The positions `positions::read` gives for two vertices stored as
/// `component` (a glTF component type), `rows` being their bytes, each
/// padded to `stride`.
fn read_positions(
    component: u32,
    normalized: bool,
    rows: &[Vec<u8>],
    stride: usize,
) -> Vec<[f32; 3]> {
    let mut data = Vec::new();
    for row in rows {
        data.extend_from_slice(row);
        data.resize(data.len() + stride - row.len(), 0);
    }
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},
            "buffers":[{{"byteLength":{len}}}],
            "bufferViews":[{{"buffer":0,"byteLength":{len},"byteStride":{stride}}}],
            "accessors":[{{"bufferView":0,"componentType":{component},"count":{count},
                           "type":"VEC3","normalized":{normalized}}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}]}}"#,
        len = data.len(),
        count = rows.len(),
    );
    let gltf = gltf::Gltf::from_slice_without_validation(json.as_bytes()).expect("the document");
    let mesh = gltf.document.meshes().next().expect("a mesh");
    let prim = mesh.primitives().next().expect("a primitive");
    crate::positions::read(&prim, &[Some(data)]).expect("positions")
}

fn bytes<const N: usize, T: Copy>(parts: [T; 3], to: impl Fn(T) -> [u8; N]) -> Vec<u8> {
    parts.iter().flat_map(|p| to(*p)).collect()
}

#[test]
fn positions_read_back_as_floats_for_every_component_type() {
    const I8: u32 = 5120;
    const U8: u32 = 5121;
    const I16: u32 = 5122;
    const U16: u32 = 5123;
    const F32: u32 = 5126;
    let close = |got: &[[f32; 3]], want: &[[f32; 3]], what: &str| {
        assert_eq!(got.len(), want.len(), "{what}");
        for (g, w) in got.iter().zip(want) {
            for axis in 0..3 {
                assert!((g[axis] - w[axis]).abs() < 1e-6, "{what}: {g:?} vs {w:?}");
            }
        }
    };

    // Signed 8 bit: normalized scales by 127 and clamps -128 to -1.
    let i8_rows = [
        bytes([127_i8, -128, 0], i8::to_le_bytes),
        bytes([-127_i8, 64, -1], i8::to_le_bytes),
    ];
    close(
        &read_positions(I8, true, &i8_rows, 4),
        &[[1.0, -1.0, 0.0], [-1.0, 64.0 / 127.0, -1.0 / 127.0]],
        "i8 normalized",
    );
    close(
        &read_positions(I8, false, &i8_rows, 4),
        &[[127.0, -128.0, 0.0], [-127.0, 64.0, -1.0]],
        "i8",
    );

    let u8_rows = [
        bytes([255_u8, 0, 51], u8::to_le_bytes),
        bytes([128_u8, 1, 254], u8::to_le_bytes),
    ];
    close(
        &read_positions(U8, true, &u8_rows, 4),
        &[[1.0, 0.0, 0.2], [128.0 / 255.0, 1.0 / 255.0, 254.0 / 255.0]],
        "u8 normalized",
    );
    close(
        &read_positions(U8, false, &u8_rows, 4),
        &[[255.0, 0.0, 51.0], [128.0, 1.0, 254.0]],
        "u8",
    );

    // Signed 16 bit: -32768 clamps to -1 when normalized.
    let i16_rows = [
        bytes([32767_i16, -32768, 16384], i16::to_le_bytes),
        bytes([-32767_i16, 1, -1], i16::to_le_bytes),
    ];
    close(
        &read_positions(I16, true, &i16_rows, 8),
        &[
            [1.0, -1.0, 16384.0 / 32767.0],
            [-1.0, 1.0 / 32767.0, -1.0 / 32767.0],
        ],
        "i16 normalized",
    );
    close(
        &read_positions(I16, false, &i16_rows, 8),
        &[[32767.0, -32768.0, 16384.0], [-32767.0, 1.0, -1.0]],
        "i16",
    );

    let u16_rows = [
        bytes([65535_u16, 0, 32768], u16::to_le_bytes),
        bytes([1_u16, 65534, 6553], u16::to_le_bytes),
    ];
    close(
        &read_positions(U16, true, &u16_rows, 8),
        &[
            [1.0, 0.0, 32768.0 / 65535.0],
            [1.0 / 65535.0, 65534.0 / 65535.0, 6553.0 / 65535.0],
        ],
        "u16 normalized",
    );
    close(
        &read_positions(U16, false, &u16_rows, 8),
        &[[65535.0, 0.0, 32768.0], [1.0, 65534.0, 6553.0]],
        "u16",
    );

    // Floats are read as stored, normalized or not.
    let f32_rows = [
        bytes([1.5_f32, -2.25, 0.0], f32::to_le_bytes),
        bytes([-0.5_f32, 100.0, 3.0], f32::to_le_bytes),
    ];
    close(
        &read_positions(F32, false, &f32_rows, 12),
        &[[1.5, -2.25, 0.0], [-0.5, 100.0, 3.0]],
        "f32",
    );
}
