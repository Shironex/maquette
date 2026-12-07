//! Reading GLB and glTF files without Blender: the analysis the inbox
//! checks run on (counts, textures, the rig and two geometry heuristics),
//! a model's parts and what in it moves (rig, clips and parts), its VRM
//! readiness and a VRM 1.0 writer, texture sizes from image headers, the
//! matrix math they share, a pure Rust meshopt decoder that unpacks
//! compressed GLB models into plain ones, clips from skeleton only GLBs
//! added to a rigged model,
//! and small generated fixture models with known flaws. It is pure logic on
//! bytes and uses only the maquette-base crate.

pub mod add_clips;
pub mod analyse;
pub mod extras;
pub mod fixture;
pub mod images;
pub mod math;
pub mod meshopt;
pub mod motion;
pub mod parts;
mod positions;
pub mod vrm;

/// Registers this crate's IPC types (the GLB report the inbox shows, with
/// the VRM readiness in it) with the shell's TypeScript export;
/// `maquette_core::types` folds it in with the core's.
pub fn register(types: specta::Types) -> specta::Types {
    let types = vrm::register(types);
    types
        .register::<analyse::RigKind>()
        .register::<analyse::TextureInfo>()
        .register::<analyse::PbrMaps>()
        .register::<analyse::JointCount>()
        .register::<analyse::FingerWeights>()
        .register::<analyse::Islands>()
        .register::<analyse::ClipTravel>()
        .register::<analyse::GlbReport>()
}

#[cfg(test)]
mod tests {
    #[test]
    fn register_names_the_glb_report_types() {
        let types = super::register(specta::Types::default());
        let names: Vec<String> = types
            .into_unsorted_iter()
            .map(|t| t.name.to_string())
            .collect();
        for expected in [
            "RigKind",
            "TextureInfo",
            "PbrMaps",
            "GlbReport",
            "Islands",
            "VrmReadiness",
            "VrmFinding",
            "RestPose",
        ] {
            assert!(names.iter().any(|n| n == expected), "missing {expected}");
        }
    }
}
