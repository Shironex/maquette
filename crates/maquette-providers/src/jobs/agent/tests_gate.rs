//! Tests for the fixes of the Tripo Studio merge gate: keys that belong to
//! one send, a report after a cancel, a failure reason that is kept clean.

use super::StudioReport;
use super::tests::{MODEL_TASK, PROJECT, World, model_done, report};
use crate::jobs::JobState;
use crate::ledger::SpendOutcome;
use crate::presets::PresetVariant;
use crate::studio::{StudioStepKind, StudioTaskStatus};

#[test]
fn a_job_id_used_again_after_clear_gets_a_new_key() {
    let world = World::new();
    let first = world.send("stone-lantern", PresetVariant::Prop, false);
    let claimed = world
        .jobs
        .claim_studio(PROJECT, &first.id, false)
        .expect("claim");
    world
        .jobs
        .fail_studio(PROJECT, &first.id, &claimed.claim, "no luck", None)
        .expect("fail");
    world.jobs.clear_finished(PROJECT).expect("clear");

    let second = world.send("stone-lantern", PresetVariant::Prop, false);
    assert_eq!(second.id, first.id, "the cleared id is numbered again");
    let again = world
        .jobs
        .claim_studio(PROJECT, &second.id, false)
        .expect("claim");
    assert_ne!(
        again.plan.model.idempotency_key, claimed.plan.model.idempotency_key,
        "the old task must not come back for the new send"
    );
}

#[test]
fn a_restart_and_a_claim_again_keep_the_keys() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let one = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim");
    world
        .jobs
        .report_studio(
            PROJECT,
            &job.id,
            &one.claim,
            &StudioReport {
                task_id: MODEL_TASK.to_string(),
                ..model_done()
            },
        )
        .expect("report");
    // A takeover keeps them.
    let two = world
        .jobs
        .claim_studio(PROJECT, &job.id, true)
        .expect("takeover");
    assert_eq!(
        one.plan.model.idempotency_key,
        two.plan.model.idempotency_key
    );
    // So does a restart.
    world.jobs.close();
    world.jobs.open_workspace(&world.root, &world.config);
    let three = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim after restart");
    assert_eq!(
        one.plan.model.idempotency_key,
        three.plan.model.idempotency_key
    );
    let step = &three.job.agent.expect("run").steps[0];
    assert_eq!(step.key, one.plan.model.idempotency_key);
}

#[test]
fn a_send_waiting_for_an_agent_shows_no_run_yet() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    assert_eq!(job.state, JobState::WaitingForAgent);
    assert!(job.agent.is_none(), "the nonce alone is not a run");
}

fn running() -> StudioReport {
    report(StudioStepKind::Model, MODEL_TASK, StudioTaskStatus::Running)
}

/// A claimed send of the lantern, and its claim.
fn claimed(world: &World) -> (String, String) {
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let claim = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim")
        .claim;
    (job.id, claim)
}

#[test]
fn a_first_report_after_the_cancel_writes_a_settled_pair() {
    let world = World::new();
    let (id, claim) = claimed(&world);
    world.jobs.cancel(PROJECT, &id).expect("cancel");
    assert!(world.spends().is_empty(), "no task was known at the cancel");

    // The agent had made the task already and reports it now.
    let next = world
        .jobs
        .report_studio(PROJECT, &id, &claim, &running())
        .expect("report");
    assert!(next.cancelled);
    assert_eq!(next.cancel_tasks, vec![MODEL_TASK.to_string()]);
    let spends = world.spends();
    assert_eq!(spends.len(), 1);
    assert_eq!(spends[0].outcome, SpendOutcome::Cancelled, "never pending");
    assert!(spends[0].settled_at_ms.is_some());
    assert_eq!(spends[0].credits, 0.0, "nothing finished yet");

    // It finished before the cancel reached Studio: the credits are spent.
    world
        .jobs
        .report_studio(PROJECT, &id, &claim, &model_done())
        .expect("success");
    let spends = world.spends();
    assert_eq!(spends.len(), 1, "one send, settled again");
    assert_eq!(spends[0].outcome, SpendOutcome::Cancelled);
    assert_eq!(spends[0].credits, 30.0, "the finished model is spent");
    assert!(spends[0].estimated);
}

#[test]
fn a_success_reported_after_the_cancel_corrects_the_settlement() {
    let world = World::new();
    let (id, claim) = claimed(&world);
    world
        .jobs
        .report_studio(PROJECT, &id, &claim, &running())
        .expect("running");
    world.jobs.cancel(PROJECT, &id).expect("cancel");
    let spends = world.spends();
    assert_eq!(spends[0].outcome, SpendOutcome::Cancelled);
    assert_eq!(spends[0].credits, 0.0);

    let done = StudioReport {
        credits: Some(28.0),
        ..model_done()
    };
    world
        .jobs
        .report_studio(PROJECT, &id, &claim, &done)
        .expect("success after the cancel");
    let spends = world.spends();
    assert_eq!(spends.len(), 1);
    assert_eq!(spends[0].credits, 28.0, "what Studio reported");
    assert!(!spends[0].estimated);
    // The same word again changes nothing.
    world
        .jobs
        .report_studio(PROJECT, &id, &claim, &done)
        .expect("again");
    assert_eq!(world.spends().len(), 1);
}

#[test]
fn a_cancelled_send_takes_a_report_only_from_the_agent_that_held_it() {
    let world = World::new();
    let (id, claim) = claimed(&world);
    world.jobs.cancel(PROJECT, &id).expect("cancel");
    let wrong = world
        .jobs
        .report_studio(PROJECT, &id, "claim-not-mine", &running());
    let message = wrong.expect_err("not the holder").to_string();
    assert!(message.contains("cancelled in Maquette"), "{message}");
    assert!(world.spends().is_empty(), "nothing was written");
    let job = world.jobs.get(PROJECT, &id).expect("job");
    assert!(job.agent.is_some_and(|a| a.steps.is_empty()));
    assert_eq!(job.remote_id, None);

    // A send cancelled before any claim has no holder at all.
    let other = World::new();
    let waiting = other.send("stone-lantern", PresetVariant::Prop, false);
    other.jobs.cancel(PROJECT, &waiting.id).expect("cancel");
    assert!(
        other
            .jobs
            .report_studio(PROJECT, &waiting.id, &claim, &running())
            .is_err()
    );
    assert!(other.spends().is_empty());
}

#[test]
fn a_failure_reason_never_keeps_a_link_or_a_signed_query() {
    let world = World::new();
    let (id, claim) = claimed(&world);
    let reason = "Download failed for https://tripo-data.example/model.glb?X-Amz-Signature=abc123&X-Amz-Credential=k \
                  (see http://host/x), retry with token=secret later\nsecond line";
    let job = world
        .jobs
        .fail_studio(PROJECT, &id, &claim, reason, None)
        .expect("fail");
    let message = job.message.expect("message");
    for leaked in ["https://", "http://", "Amz", "abc123", "secret", "token="] {
        assert!(!message.contains(leaked), "{leaked} in {message}");
    }
    assert!(
        message.contains("Download failed for [link removed]"),
        "{message}"
    );
    assert!(!message.contains('\n'), "one line");
    // The saved file is the one that syncs: it holds no link either.
    let dir = maquette_model::project::dir(&world.root, &world.config.layout, PROJECT)
        .expect("project dir");
    let file = std::fs::read_to_string(dir.join(crate::jobs::JOBS_FILE)).expect("providers.json");
    assert!(file.contains("Download failed"), "the reason is saved");
    assert!(
        !file.contains("X-Amz") && !file.contains("abc123"),
        "{file}"
    );
}

#[test]
fn a_long_failure_reason_is_cut() {
    let world = World::new();
    let (id, claim) = claimed(&world);
    let reason = "word ".repeat(400);
    let job = world
        .jobs
        .fail_studio(PROJECT, &id, &claim, &reason, None)
        .expect("fail");
    let message = job.message.expect("message");
    assert!(
        message.chars().count() <= 600 + "Tripo Studio: ".len(),
        "{}",
        message.len()
    );
}

/// A claimed send whose model task finished, ready to take a delivery.
fn ready(world: &World) -> (String, String) {
    let (id, claim) = claimed(world);
    world
        .jobs
        .report_studio(PROJECT, &id, &claim, &model_done())
        .expect("model done");
    (id, claim)
}

#[test]
fn a_delivery_from_the_workspaces_own_folders_is_refused() {
    let world = World::new();
    let (id, claim) = ready(&world);
    let glb = maquette_glb::fixture::clean_prop();
    let layout = &world.config.layout;
    for folder in [
        layout.inbox.as_str(),
        layout.projects.as_str(),
        layout.cache.as_str(),
        "trash",
    ] {
        let dir = world.root.join(folder).join("nested");
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("model.glb");
        std::fs::write(&file, &glb).expect("glb");
        let message = world
            .jobs
            .deliver_studio(PROJECT, &id, &claim, &file, &[], None)
            .expect_err(folder)
            .to_string();
        assert!(message.contains("own folders"), "{folder}: {message}");
    }
    // A file beside them is fine.
    let file = world.glb("download.glb", &glb);
    world
        .jobs
        .deliver_studio(PROJECT, &id, &claim, &file, &[], None)
        .expect("delivers");
}

#[cfg(unix)]
#[test]
fn a_delivery_that_is_a_link_is_refused() {
    let world = World::new();
    let (id, claim) = ready(&world);
    let real = world.glb("real.glb", &maquette_glb::fixture::clean_prop());
    let link = world.root.join("link.glb");
    std::os::unix::fs::symlink(&real, &link).expect("link");
    let message = world
        .jobs
        .deliver_studio(PROJECT, &id, &claim, &link, &[], None)
        .expect_err("a link")
        .to_string();
    assert!(message.contains("is a link"), "{message}");
    // A link in the way of a folder does not hide the inbox either.
    let inbox = world.root.join(&world.config.layout.inbox);
    std::fs::create_dir_all(&inbox).expect("inbox");
    std::fs::write(inbox.join("m.glb"), maquette_glb::fixture::clean_prop()).expect("glb");
    let folder = world.root.join("shortcut");
    std::os::unix::fs::symlink(&inbox, &folder).expect("link");
    let via = world
        .jobs
        .deliver_studio(PROJECT, &id, &claim, &folder.join("m.glb"), &[], None)
        .expect_err("through a linked folder")
        .to_string();
    assert!(via.contains("own folders"), "{via}");
}

/// A path spelled in another case still leads into the inbox where the file
/// system folds case, so it is refused there as well.
#[cfg(any(target_os = "macos", target_os = "windows"))]
#[test]
fn a_delivery_spelled_in_another_case_is_still_in_the_own_folders() {
    let world = World::new();
    let (id, claim) = ready(&world);
    let dir = world.root.join(&world.config.layout.inbox);
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("m.glb"), maquette_glb::fixture::clean_prop()).expect("glb");
    let shouted = world.root.join(world.config.layout.inbox.to_uppercase());
    let message = world
        .jobs
        .deliver_studio(PROJECT, &id, &claim, &shouted.join("m.glb"), &[], None)
        .expect_err("same folder")
        .to_string();
    assert!(message.contains("own folders"), "{message}");
}
