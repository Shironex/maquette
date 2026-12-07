//! Tests for the face limit a Tripo Studio send asks for when its preset
//! is adaptive: Studio has no adaptive (left out, HD makes a million
//! triangles), so the send asks for the workspace's triangles per model.

use serde_json::json;

use super::tests::{MODEL_TASK, PROJECT, World, report};
use crate::jobs::{JobKey, update};
use crate::presets::PresetVariant;
use crate::studio::{StudioStepKind, StudioTaskStatus};

#[test]
fn an_adaptive_preset_asks_studio_for_the_workspace_budget() {
    let world = World::new();
    assert_eq!(world.config.budgets.tris_per_model, 60_000);
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let settings = job.tripo_studio.clone().expect("studio settings");
    assert_eq!(settings.face_limit, 60_000, "the prop preset is adaptive");
    assert!(job.summary().contains("60,000 faces"), "{}", job.summary());
    let claimed = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim");
    assert_eq!(claimed.plan.model.args["face_limit"], json!(60_000));
    // A preset with its own face limit keeps it.
    let hero = world.send("hero", PresetVariant::Character, false);
    assert_eq!(hero.tripo_studio.expect("studio").face_limit, 50_000);
}

#[test]
fn an_older_adaptive_send_asks_for_the_budget_when_claimed() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let key = JobKey::new(PROJECT, &job.id);
    // As an older build saved it: adaptive, so Studio would make its maximum.
    update(&world.jobs.shared, &key, true, |stored| {
        if let Some(s) = stored.job.tripo_studio.as_mut() {
            s.face_limit = 0;
        }
        Ok(())
    })
    .expect("older record");
    let claimed = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim");
    assert_eq!(claimed.plan.model.args["face_limit"], json!(60_000));
    assert_eq!(
        claimed.job.tripo_studio.expect("studio").face_limit,
        60_000,
        "studioSettings show the number sent"
    );
}

#[test]
fn a_send_whose_model_task_went_out_keeps_what_it_asked_for() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let claim = world
        .jobs
        .claim_studio(PROJECT, &job.id, true)
        .expect("claim")
        .claim;
    world
        .jobs
        .report_studio(
            PROJECT,
            &job.id,
            &claim,
            &report(StudioStepKind::Model, MODEL_TASK, StudioTaskStatus::Running),
        )
        .expect("report");
    let key = JobKey::new(PROJECT, &job.id);
    update(&world.jobs.shared, &key, true, |stored| {
        if let Some(s) = stored.job.tripo_studio.as_mut() {
            s.face_limit = 0;
        }
        Ok(())
    })
    .expect("older record");
    let again = world
        .jobs
        .claim_studio(PROJECT, &job.id, true)
        .expect("takeover");
    assert!(
        again.plan.model.args.get("face_limit").is_none(),
        "the task already made is what it is"
    );
}
