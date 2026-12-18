//! Tests for the clips of a Tripo Studio delivery: Studio keeps each
//! retargeted motion as a skeleton only GLB beside a rigged model with no
//! animation, so the agent delivers them with the model and Maquette adds
//! them, saying which clips the send asked for arrived.

use std::path::PathBuf;

use super::tests::{PROJECT, RIG_TASK, RIGGED_ID, World, model_done, report};
use super::{ClipStatus, StudioClip, StudioReport};
use crate::jobs::JobState;
use crate::presets::PresetVariant;
use crate::studio::{StudioStepKind, StudioTaskStatus};
use maquette_glb::fixture::{character_still, skeleton_clip};

/// A character send claimed, its model and rig done and the clips in
/// `retargeted` retargeted. Answers the job id and the claim.
fn rigged(world: &World, retargeted: &[&str]) -> (String, String) {
    let job = world.send("hero", PresetVariant::Character, false);
    let claim = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim")
        .claim;
    world
        .jobs
        .report_studio(PROJECT, &job.id, &claim, &model_done())
        .expect("model");
    let rig = StudioReport {
        model_id: Some(RIGGED_ID.into()),
        ..report(StudioStepKind::Rig, RIG_TASK, StudioTaskStatus::Success)
    };
    world
        .jobs
        .report_studio(PROJECT, &job.id, &claim, &rig)
        .expect("rig");
    for (n, motion) in retargeted.iter().enumerate() {
        let done = StudioReport {
            motion: Some((*motion).to_string()),
            model_id: Some(RIGGED_ID.into()),
            ..report(
                StudioStepKind::Retarget,
                &format!("3f0c6a52-0000-4000-8000-00000000010{n}"),
                StudioTaskStatus::Success,
            )
        };
        world
            .jobs
            .report_studio(PROJECT, &job.id, &claim, &done)
            .expect("retarget");
    }
    (job.id, claim)
}

fn clip(world: &World, name: &str) -> PathBuf {
    world.glb(
        &format!("{name}-clip.glb"),
        &skeleton_clip(name, "mixamorig:"),
    )
}

fn statuses(clips: &[super::ClipOutcome]) -> Vec<(&str, ClipStatus)> {
    clips.iter().map(|c| (c.name.as_str(), c.status)).collect()
}

#[test]
fn the_clip_files_land_in_the_model_with_it() {
    let world = World::new();
    let (id, claim) = rigged(&world, &["preset:idle", "preset:walk"]);
    let model = world.glb("hero.glb", &character_still());
    let clips = [
        StudioClip {
            motion: "preset:idle".into(),
            path: clip(&world, "idle"),
        },
        // The short name does as well.
        StudioClip {
            motion: "walk".into(),
            path: clip(&world, "walk"),
        },
    ];
    let delivered = world
        .jobs
        .deliver_studio(PROJECT, &id, &claim, &model, &clips, None)
        .expect("deliver");
    assert_eq!(delivered.job.state, JobState::Inbox);
    assert_eq!(
        statuses(&delivered.clips),
        vec![("idle", ClipStatus::Added), ("walk", ClipStatus::Added)]
    );
    let message = delivered.job.message.clone().unwrap_or_default();
    assert!(message.contains("With the clips idle, walk"), "{message}");
    assert!(!message.contains("Without"), "{message}");
    let inbox = maquette_model::sends::inbox_dir(&world.root, &world.config);
    let landed = std::fs::read(inbox.join(&delivered.inbox_file)).expect("landed");
    let report = maquette_glb::analyse::analyse_bytes(&landed, &world.root).expect("analyse");
    assert_eq!(report.animations, vec!["idle", "walk"]);
    assert_eq!(report.skins, 1);
    // The inbox checks hear which clips the send asked for.
    assert_eq!(
        crate::jobs::send_notes(&delivered.job).clips,
        vec!["idle", "walk"]
    );
}

#[test]
fn a_retargeted_clip_left_out_of_the_delivery_is_named() {
    let world = World::new();
    let (id, claim) = rigged(&world, &["preset:idle", "preset:walk"]);
    let model = world.glb("hero.glb", &character_still());
    let clips = [StudioClip {
        motion: "preset:idle".into(),
        path: clip(&world, "idle"),
    }];
    let delivered = world
        .jobs
        .deliver_studio(PROJECT, &id, &claim, &model, &clips, None)
        .expect("deliver");
    assert_eq!(
        statuses(&delivered.clips),
        vec![
            ("idle", ClipStatus::Added),
            ("walk", ClipStatus::NotDelivered)
        ]
    );
    let message = delivered.job.message.unwrap_or_default();
    assert!(
        message.contains("Without the clips walk (retargeted but not delivered)"),
        "{message}"
    );
}

#[test]
fn a_clip_of_another_skeleton_is_refused_and_the_model_still_lands() {
    let world = World::new();
    let (id, claim) = rigged(&world, &["preset:idle"]);
    let model = world.glb("hero.glb", &character_still());
    let other = world.glb("idle-other.glb", &skeleton_clip("idle", "x_"));
    let delivered = world
        .jobs
        .deliver_studio(
            PROJECT,
            &id,
            &claim,
            &model,
            &[StudioClip {
                motion: "idle".into(),
                path: other,
            }],
            None,
        )
        .expect("deliver");
    assert_eq!(delivered.clips[0].status, ClipStatus::Refused);
    assert_eq!(
        delivered.clips[0].reason.as_deref(),
        Some("none of its bones are in the model")
    );
    // Not retargeted and never delivered reads as such.
    assert_eq!(
        statuses(&delivered.clips),
        vec![
            ("idle", ClipStatus::Refused),
            ("walk", ClipStatus::NotRetargeted)
        ]
    );
}

#[test]
fn an_oversized_clip_file_is_refused_alone_and_the_rest_lands() {
    let world = World::new();
    let (id, claim) = rigged(&world, &["preset:idle", "preset:walk"]);
    let model = world.glb("hero.glb", &character_still());
    let idle = clip(&world, "idle");
    let big = world.root.join("walk-clip.glb");
    let file = std::fs::File::create(&big).expect("file");
    file.set_len(maquette_glb::add_clips::MAX_CLIP_BYTES as u64 + 1)
        .expect("size");
    let delivered = world
        .jobs
        .deliver_studio(
            PROJECT,
            &id,
            &claim,
            &model,
            &[
                StudioClip {
                    motion: "walk".into(),
                    path: big,
                },
                StudioClip {
                    motion: "idle".into(),
                    path: idle,
                },
            ],
            None,
        )
        .expect("deliver");
    assert_eq!(
        statuses(&delivered.clips),
        vec![("idle", ClipStatus::Added), ("walk", ClipStatus::Refused)]
    );
    assert_eq!(
        delivered.clips[1].reason.as_deref(),
        Some("it is over 64 MB, more than a skeleton only clip needs")
    );
    assert_eq!(delivered.job.state, JobState::Inbox);
}

#[test]
fn clips_the_send_did_not_ask_for_or_cannot_be_read_stop_the_delivery() {
    let world = World::new();
    let (id, claim) = rigged(&world, &["preset:idle"]);
    let model = world.glb("hero.glb", &character_still());
    let idle = clip(&world, "idle");
    let deliver = |clips: &[StudioClip]| {
        world
            .jobs
            .deliver_studio(PROJECT, &id, &claim, &model, clips, None)
            .expect_err("refused")
            .to_string()
    };
    let unknown = deliver(&[StudioClip {
        motion: "dance".into(),
        path: idle.clone(),
    }]);
    assert!(unknown.contains("does not retarget dance"), "{unknown}");
    let twice = deliver(&[
        StudioClip {
            motion: "idle".into(),
            path: idle.clone(),
        },
        StudioClip {
            motion: "preset:idle".into(),
            path: idle.clone(),
        },
    ]);
    assert!(twice.contains("passed twice"), "{twice}");
    let missing = deliver(&[StudioClip {
        motion: "idle".into(),
        path: world.root.join("nowhere.glb"),
    }]);
    assert!(missing.contains("nowhere.glb"), "{missing}");
    let inbox = maquette_model::sends::inbox_dir(&world.root, &world.config);
    std::fs::create_dir_all(&inbox).expect("inbox");
    let inside = inbox.join("idle.glb");
    std::fs::write(&inside, skeleton_clip("idle", "mixamorig:")).expect("clip");
    let own = deliver(&[StudioClip {
        motion: "idle".into(),
        path: inside,
    }]);
    assert!(own.contains("workspace's own folders"), "{own}");
    // Nothing landed: the send still waits for its delivery.
    let job = world.jobs.get(PROJECT, &id).expect("job");
    assert_eq!(job.state, JobState::Running);
}

#[test]
fn a_prop_takes_no_clip_files() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let claim = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim")
        .claim;
    world
        .jobs
        .report_studio(PROJECT, &job.id, &claim, &model_done())
        .expect("model");
    let model = world.glb("lantern.glb", &maquette_glb::fixture::clean_prop());
    let clips = [StudioClip {
        motion: "idle".into(),
        path: clip(&world, "idle"),
    }];
    let refused = world
        .jobs
        .deliver_studio(PROJECT, &job.id, &claim, &model, &clips, None)
        .expect_err("refused")
        .to_string();
    assert!(refused.contains("takes no clip files"), "{refused}");
    let delivered = world
        .jobs
        .deliver_studio(PROJECT, &job.id, &claim, &model, &[], None)
        .expect("deliver");
    assert!(delivered.clips.is_empty());
    assert_eq!(
        delivered.job.message.as_deref(),
        Some("In the Inbox, ready for its checks")
    );
}
