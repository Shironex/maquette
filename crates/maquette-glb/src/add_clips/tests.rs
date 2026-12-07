use std::path::Path;

use super::{ClipAdded, ClipFile, add_clips, animation_names};
use crate::analyse::analyse_bytes;
use crate::fixture::{character, character_still, clean_prop, skeleton_clip};

#[test]
fn skeleton_only_clips_land_on_the_rigged_model() {
    let model = character_still();
    assert!(animation_names(&model).is_empty());
    let idle = skeleton_clip("idle", "mixamorig:");
    let walk = skeleton_clip("walk", "mixamorig:");
    let merged = add_clips(
        &model,
        &[
            ClipFile {
                name: "idle",
                bytes: &idle,
            },
            ClipFile {
                name: "walk",
                bytes: &walk,
            },
        ],
    )
    .expect("merge");
    let added = ClipAdded::Added {
        channels: 2,
        skipped: 0,
    };
    assert_eq!(merged.clips, vec![added.clone(), added]);
    assert_eq!(merged.animations, vec!["idle", "walk"]);
    let report = analyse_bytes(&merged.bytes, Path::new(".")).expect("analyse");
    assert_eq!(report.animations, vec!["idle", "walk"]);
    assert_eq!(report.skins, 1);
    let before = analyse_bytes(&model, Path::new(".")).expect("analyse");
    assert_eq!(report.triangles, before.triangles, "the mesh is untouched");
    assert_eq!(report.textures.len(), before.textures.len());
}

#[test]
fn bones_are_matched_without_the_rigs_prefix() {
    let model = character_still();
    let clip = skeleton_clip("run", "Tripo:");
    let merged = add_clips(
        &model,
        &[ClipFile {
            name: "run",
            bytes: &clip,
        }],
    )
    .expect("merge");
    assert!(matches!(merged.clips[0], ClipAdded::Added { .. }));
}

#[test]
fn a_clip_of_another_skeleton_or_no_glb_is_refused_and_the_rest_kept() {
    let model = character_still();
    let other = skeleton_clip("dance", "x_");
    let walk = skeleton_clip("walk", "mixamorig:");
    let merged = add_clips(
        &model,
        &[
            ClipFile {
                name: "dance",
                bytes: &other,
            },
            ClipFile {
                name: "jump",
                bytes: b"not a glb",
            },
            ClipFile {
                name: "wave",
                bytes: &clean_prop(),
            },
            ClipFile {
                name: "walk",
                bytes: &walk,
            },
        ],
    )
    .expect("merge");
    let reasons: Vec<String> = merged
        .clips
        .iter()
        .map(|c| match c {
            ClipAdded::Refused(reason) => reason.clone(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(reasons[0], "none of its bones are in the model");
    assert_eq!(reasons[1], "it is not a well formed .glb");
    assert_eq!(reasons[2], "it holds no animation");
    assert!(reasons[3].starts_with("Added"), "{}", reasons[3]);
    assert_eq!(merged.animations, vec!["walk"]);
}

#[test]
fn a_clip_the_model_has_already_is_left() {
    let model = character(false);
    assert_eq!(animation_names(&model), vec!["Idle"]);
    let idle = skeleton_clip("idle", "mixamorig:");
    let merged = add_clips(
        &model,
        &[ClipFile {
            name: "idle",
            bytes: &idle,
        }],
    )
    .expect("merge");
    assert_eq!(merged.clips, vec![ClipAdded::AlreadyThere]);
    assert_eq!(merged.animations, vec!["Idle"]);
}

#[test]
fn a_model_that_is_not_a_glb_is_refused() {
    let clip = skeleton_clip("idle", "mixamorig:");
    assert!(
        add_clips(
            b"glTF but not really",
            &[ClipFile {
                name: "idle",
                bytes: &clip,
            }],
        )
        .is_err()
    );
}
