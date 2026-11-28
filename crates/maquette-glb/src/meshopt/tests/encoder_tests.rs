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
