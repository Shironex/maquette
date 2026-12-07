//! Tests for the second round of merge gate fixes: an agent that is told
//! when saving its records is paused.

use std::fs;

use super::tests::{MODEL_TASK, PROJECT, World, report};
use crate::jobs::{JOBS_FILE, JobState, StudioError};
use crate::presets::PresetVariant;
use crate::studio::{StudioStepKind, StudioTaskStatus};

/// Writes over the project's jobs file with `text`.
fn overwrite(world: &World, text: &str) {
    let dir = maquette_model::project::dir(&world.root, &world.config.layout, PROJECT)
        .expect("project dir");
    fs::write(dir.join(JOBS_FILE), text).expect("jobs file");
}

fn paused(error: StudioError) -> String {
    let message = error.to_string();
    assert!(message.contains("paused"), "{message}");
    assert!(message.contains("reopen the workspace"), "{message}");
    message
}

/// The file turns unreadable while the workspace is open (a newer Maquette
/// synced its own in): the agent's calls say saving is paused and why.
#[test]
fn an_agent_is_told_when_saving_its_records_is_paused() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let claimed = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim");
    let before = fs::read_to_string(
        maquette_model::project::dir(&world.root, &world.config.layout, PROJECT)
            .expect("dir")
            .join(JOBS_FILE),
    )
    .expect("saved");

    let newer = r#"{ "version": 99, "jobs": [] }"#;
    overwrite(&world, newer);
    let running = report(StudioStepKind::Model, MODEL_TASK, StudioTaskStatus::Running);
    let why = paused(
        world
            .jobs
            .report_studio(PROJECT, &job.id, &claimed.claim, &running)
            .expect_err("report"),
    );
    assert!(why.contains("newer Maquette"), "names the cause: {why}");
    paused(
        world
            .jobs
            .claim_studio(PROJECT, &job.id, true)
            .expect_err("claim"),
    );
    paused(
        world
            .jobs
            .fail_studio(PROJECT, &job.id, &claimed.claim, "gave up", None)
            .expect_err("fail"),
    );
    let glb = world.glb("download.glb", &maquette_glb::fixture::clean_prop());
    paused(
        world
            .jobs
            .deliver_studio(PROJECT, &job.id, &claimed.claim, &glb, &[], None)
            .expect_err("deliver"),
    );
    assert_eq!(
        fs::read_to_string(
            maquette_model::project::dir(&world.root, &world.config.layout, PROJECT)
                .expect("dir")
                .join(JOBS_FILE)
        )
        .expect("read"),
        newer,
        "the file is left as it was found"
    );

    // Once the file reads again, the open records are the ones saved.
    overwrite(&world, &before);
    let again = world
        .jobs
        .report_studio(PROJECT, &job.id, &claimed.claim, &running)
        .expect("saving resumes");
    assert_eq!(again.job.state, JobState::Running);
}
