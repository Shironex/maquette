//! A clip on its own: the skeleton only GLB a generator hands back for a
//! retargeted motion, beside a rigged model with no clips.

use serde_json::json;

use super::builder::Builder;
use super::skeleton::{skeleton, world_positions};

/// A clip on its own, the way a generator hands back a retargeted motion:
/// the character's skeleton (bone names with `prefix` in place of
/// `mixamorig:`), a skin and one animation called `name` that bobs the hips
/// and turns the left arm. No mesh.
pub fn skeleton_clip(name: &str, prefix: &str) -> Vec<u8> {
    let joints = skeleton();
    let world = world_positions(&joints);
    let mut b = Builder::default();
    let ibm: Vec<f32> = world
        .iter()
        .flat_map(|p| {
            [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -p[0], -p[1], -p[2],
                1.0,
            ]
        })
        .collect();
    let ibm = b.floats(&ibm, "MAT4", 16, None, false);
    let times = b.floats(&[0.0, 0.5, 1.0], "SCALAR", 1, None, true);
    let hips = world[0];
    let bob = b.floats(
        &[
            hips[0],
            hips[1],
            hips[2],
            hips[0],
            hips[1] + 0.03,
            hips[2],
            hips[0],
            hips[1],
            hips[2],
        ],
        "VEC3",
        3,
        None,
        false,
    );
    let turn = b.floats(
        &[
            0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.258_819, 0.965_926, 0.0, 0.0, 0.0, 1.0,
        ],
        "VEC4",
        4,
        None,
        false,
    );
    let arm = joints
        .iter()
        .position(|(n, _, _)| n == "mixamorig:LeftArm")
        .unwrap_or(0);
    let offset = 1;
    let mut nodes = vec![json!({ "name": "Armature", "children": [offset] })];
    for (i, (full, _, t)) in joints.iter().enumerate() {
        let children: Vec<usize> = joints
            .iter()
            .enumerate()
            .filter(|(_, (_, parent, _))| *parent == Some(i))
            .map(|(c, _)| c + offset)
            .collect();
        let name = full.replacen("mixamorig:", prefix, 1);
        let mut node = json!({ "name": name, "translation": t });
        if !children.is_empty() {
            node["children"] = json!(children);
        }
        nodes.push(node);
    }
    let root = json!({
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": nodes,
        "skins": [{
            "inverseBindMatrices": ibm,
            "skeleton": offset,
            "joints": (0..joints.len()).map(|i| i + offset).collect::<Vec<_>>(),
        }],
        "animations": [{
            "name": name,
            "samplers": [
                { "input": times, "output": bob, "interpolation": "LINEAR" },
                { "input": times, "output": turn, "interpolation": "LINEAR" },
            ],
            "channels": [
                { "sampler": 0, "target": { "node": offset, "path": "translation" } },
                { "sampler": 1, "target": { "node": arm + offset, "path": "rotation" } },
            ],
        }],
    });
    b.finish(root)
}
