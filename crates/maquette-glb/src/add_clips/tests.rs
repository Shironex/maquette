use std::path::Path;

use serde_json::{Value, json};

use super::{ClipAdded, ClipFile, MAX_CLIP_BYTES, add_clips, animation_names};
use crate::analyse::analyse_bytes;
use crate::fixture::{character, character_still, clean_prop, skeleton_clip};
use crate::vrm::container::{join, split};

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

/// `glb` with its JSON edited by `edit`.
fn edited(glb: &[u8], edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let (mut json, bin) = split(glb).expect("split");
    edit(&mut json);
    join(&json, bin).expect("join")
}

fn refusal(merged: &super::Merged) -> String {
    match &merged.clips[0] {
        ClipAdded::Refused(reason) => reason.clone(),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_clip_with_an_absurd_key_count_is_refused_not_allocated() {
    let model = character_still();
    for count in [
        1u64 << 40,
        500_000_000_000_000_000,
        4_000_000_000_000_000_000,
    ] {
        let bad = edited(&skeleton_clip("walk", "mixamorig:"), |j| {
            for a in j["accessors"].as_array_mut().expect("accessors") {
                a["count"] = json!(count);
            }
        });
        let merged = add_clips(
            &model,
            &[ClipFile {
                name: "walk",
                bytes: &bad,
            }],
        )
        .expect("merge");
        assert!(
            refusal(&merged).contains("not well formed"),
            "{}",
            refusal(&merged)
        );
        assert!(merged.animations.is_empty());
    }
}

#[test]
fn keys_that_overlap_are_refused() {
    let model = character_still();
    let bad = edited(&skeleton_clip("walk", "mixamorig:"), |j| {
        // A stride under the element size would read the same bytes again.
        for v in j["bufferViews"].as_array_mut().expect("views") {
            v["byteStride"] = json!(1);
        }
    });
    let merged = add_clips(
        &model,
        &[ClipFile {
            name: "walk",
            bytes: &bad,
        }],
    )
    .expect("merge");
    assert!(matches!(merged.clips[0], ClipAdded::Refused(_)));
}

#[test]
fn a_refused_clip_leaves_the_model_as_it_was() {
    let model = character_still();
    // The first sampler's keys are fine and are copied before the second
    // sampler's output (the last accessor) is found to be broken.
    let bad = edited(&skeleton_clip("walk", "mixamorig:"), |j| {
        let last = j["accessors"].as_array().expect("accessors").len() - 1;
        j["accessors"][last]["count"] = json!(1u64 << 40);
    });
    let merged = add_clips(
        &model,
        &[ClipFile {
            name: "walk",
            bytes: &bad,
        }],
    )
    .expect("merge");
    refusal(&merged);
    let (before, before_bin) = split(&model).expect("split");
    let (after, after_bin) = split(&merged.bytes).expect("split");
    for key in ["accessors", "bufferViews", "animations"] {
        let len = |j: &Value| j.get(key).and_then(Value::as_array).map_or(0, Vec::len);
        assert_eq!(len(&before), len(&after), "{key}");
    }
    assert_eq!(before["buffers"], after["buffers"]);
    assert_eq!(before_bin.len(), after_bin.len());
}

#[test]
fn a_clip_file_over_the_clip_limit_is_refused_with_a_reason() {
    let model = character_still();
    let mut big = b"glTF".to_vec();
    big.resize(MAX_CLIP_BYTES + 1, 0);
    let merged = add_clips(
        &model,
        &[ClipFile {
            name: "walk",
            bytes: &big,
        }],
    )
    .expect("merge");
    assert_eq!(
        refusal(&merged),
        "it is over 64 MB, more than a skeleton only clip needs"
    );
}

#[test]
fn samplers_with_their_own_accessor_over_one_time_range_are_added_once() {
    let model = character_still();
    let shared = edited(&skeleton_clip("walk", "mixamorig:"), |j| {
        // The second sampler reads the same times through a second
        // accessor object, the way some exporters write them.
        let times = j["animations"][0]["samplers"][0]["input"]
            .as_u64()
            .expect("input");
        let twin = j["accessors"][usize::try_from(times).expect("index")].clone();
        let accessors = j["accessors"].as_array_mut().expect("accessors");
        accessors.push(twin);
        let at = accessors.len() - 1;
        j["animations"][0]["samplers"][1]["input"] = json!(at);
    });
    let merged = add_clips(
        &model,
        &[ClipFile {
            name: "walk",
            bytes: &shared,
        }],
    )
    .expect("merge");
    assert_eq!(
        merged.clips,
        vec![ClipAdded::Added {
            channels: 2,
            skipped: 0
        }]
    );
    let (before, _) = split(&model).expect("split");
    let (after, _) = split(&merged.bytes).expect("split");
    let grew = |key: &str| {
        let len = |j: &Value| j[key].as_array().map_or(0, Vec::len);
        len(&after) - len(&before)
    };
    // One shared time range and two outputs: three views, not four.
    assert_eq!(grew("bufferViews"), 3);
    assert_eq!(grew("accessors"), 3);
    let samplers = &after["animations"][0]["samplers"];
    assert_eq!(samplers[0]["input"], samplers[1]["input"]);
}
