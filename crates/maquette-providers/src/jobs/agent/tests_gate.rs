//! Tests for the fixes of the Tripo Studio merge gate: keys that belong to
//! one send, a report after a cancel, a failure reason that is kept clean.

use super::tests::{MODEL_TASK, PROJECT, World, model_done};
use crate::jobs::JobState;
use crate::presets::PresetVariant;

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
            &super::StudioReport {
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
