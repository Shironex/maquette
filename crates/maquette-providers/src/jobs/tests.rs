//! Tests for matching inbox file names to job ids and for what a
//! cancelled job costs.

use serde_json::json;

use super::cancel::{Stop, WITHDRAWN, mark_stopped, stopped};
use super::owner::match_job;
use super::spend;
use super::store::resume_fixup;
use super::{CancelMode, JobState, Stored, cancel_mode};
use crate::ledger::SpendOutcome;

#[test]
fn inbox_names_match_the_longest_job_id() {
    let ids = ["lantern-1", "lantern-1-2", "fox-3"];
    let find = |stem: &str| match_job(stem, ids.iter().copied());
    assert_eq!(find("lantern-1"), Some("lantern-1"));
    assert_eq!(find("Lantern_1"), Some("lantern-1"));
    assert_eq!(find("lantern-1-2"), Some("lantern-1-2"));
    assert_eq!(find("lantern-1-final"), Some("lantern-1"));
    assert_eq!(find("lantern-10"), None);
    assert_eq!(find("fox 3 v2"), Some("fox-3"));
    assert_eq!(find("wolf-1"), None);
}

/// A Meshy prop job, running with the chain given.
pub(super) fn meshy_job(state: &str, chain: serde_json::Value) -> Stored {
    serde_json::from_value(json!({
        "job": {
            "id": "lantern-1", "project": "moon-island", "asset": "lantern",
            "assetName": "Stone lantern", "provider": "meshy", "service": "meshy",
            "variant": "prop", "images": ["refs/front.png"], "state": state,
            "progress": 0.4, "createdAtMs": 1.0, "startedAtMs": 2.0,
            "viaAgent": false, "cancel": "provider", "estimate": 20.0,
        },
        "chain": chain,
    }))
    .expect("stored job")
}

/// Cancels `stored` the way `stop_job` does and returns the ledger outcome.
fn cancel(stored: &Stored) -> (String, Option<SpendOutcome>, f64, bool) {
    let before = spend::before(stored);
    let (message, refunded) = stopped(cancel_mode(stored), Stop::Cancel, stored);
    let mut after = stored.clone();
    after.job.state = JobState::Cancelled;
    after.chain.refunded = refunded;
    let line = spend::line(&before, &after, 3.0);
    let (credits, estimated) = line.as_ref().map_or((0.0, false), |l| {
        crate::ledger::charged(l.outcome, l.credits, l.estimate)
    });
    (message, line.map(|l| l.outcome), credits, estimated)
}

#[test]
fn only_a_model_task_the_provider_called_off_is_refunded() {
    let pending = meshy_job("running", json!({ "modelTask": "m-model" }));
    assert_eq!(cancel_mode(&pending), CancelMode::Provider);
    let (message, outcome, credits, _) = cancel(&pending);
    assert!(message.contains("refunds"), "{message}");
    assert_eq!(outcome, Some(SpendOutcome::Refunded));
    assert_eq!(credits, 0.0);

    // At the rig step Meshy only calls off the rig; the model was charged.
    let mut rigging = meshy_job(
        "running",
        json!({ "modelTask": "m-model", "rigTask": "m-rig", "credits": { "m-model": 20.0 } }),
    );
    rigging.job.credits = Some(20.0);
    let (message, outcome, credits, estimated) = cancel(&rigging);
    assert!(message.contains("credits are spent"), "{message}");
    assert_eq!(outcome, Some(SpendOutcome::Cancelled));
    assert_eq!(credits, 20.0);
    assert!(!estimated);
}

#[test]
fn a_resumed_job_cancelled_while_queued_has_spent_its_credits() {
    // Maquette closed while the model task ran; it is queued again on start.
    let mut resumed = meshy_job("running", json!({ "modelTask": "m-model" }));
    assert!(resume_fixup(&mut resumed));
    assert_eq!(resumed.job.state, JobState::Queued);
    assert_eq!(cancel_mode(&resumed), CancelMode::Free);
    let (message, outcome, credits, estimated) = cancel(&resumed);
    assert!(!message.contains("Nothing was spent"), "{message}");
    assert_eq!(outcome, Some(SpendOutcome::Cancelled));
    assert_eq!(credits, 20.0, "the price list stands in");
    assert!(estimated);

    // Queued before any task: free, and nothing is written.
    let fresh = meshy_job("queued", json!({}));
    let (message, outcome, _, _) = cancel(&fresh);
    assert_eq!(message, "Cancelled. Nothing was spent.");
    assert_eq!(outcome, None);
}

#[test]
fn a_withdrawn_send_reads_as_taken_back_not_denied() {
    let waiting = meshy_job("approval", json!({}));
    assert_eq!(cancel_mode(&waiting), CancelMode::Free);
    let (withdrawn, refunded) = stopped(CancelMode::Free, Stop::Withdraw, &waiting);
    assert_eq!(withdrawn, WITHDRAWN);
    assert!(!refunded);
    let (denied, _) = stopped(CancelMode::Free, Stop::Deny, &waiting);
    assert_ne!(denied, withdrawn);
}

#[test]
fn a_cancel_that_lost_the_race_leaves_a_job_that_is_over_alone() {
    // The cancel read the job as running; by the time it holds the lock a
    // delivery has put the model in the Inbox, or the job has failed.
    for state in ["inbox", "accepted", "failed", "cancelled"] {
        let mut stored = meshy_job(state, json!({ "modelTask": "m-model" }));
        stored.job.message = Some("Landed".to_string());
        let before = stored.clone();
        let outcome = mark_stopped(
            &mut stored,
            (CancelMode::Provider, Stop::Cancel),
            ("Cancelled.".to_string(), false),
        );
        assert!(outcome.is_err(), "{state}");
        assert_eq!(stored, before, "{state} stays as it was");
    }
    // A job still going is stopped.
    let mut running = meshy_job("running", json!({ "modelTask": "m-model" }));
    mark_stopped(
        &mut running,
        (CancelMode::Provider, Stop::Cancel),
        ("Cancelled.".to_string(), true),
    )
    .expect("stops");
    assert_eq!(running.job.state, JobState::Cancelled);
    assert!(running.chain.refunded);
    assert!(!running.job.denied);
}

#[test]
fn a_studio_send_claimed_during_the_cancel_is_cancelled_as_a_running_one() {
    // Read as waiting (free), claimed by an agent before the lock was held.
    let mut stored = meshy_job("running", json!({}));
    stored.job.provider = crate::jobs::Provider::TripoStudio;
    assert_eq!(cancel_mode(&stored), CancelMode::Agent);
    mark_stopped(
        &mut stored,
        (CancelMode::Free, Stop::Cancel),
        ("Cancelled. Nothing was spent.".to_string(), false),
    )
    .expect("stops");
    let message = stored.job.message.unwrap_or_default();
    assert!(
        message.contains("agent stops on its next report"),
        "{message}"
    );
}

#[test]
fn a_deny_or_withdraw_that_lost_the_race_to_an_approve_leaves_the_send_alone() {
    let say = || ("Nothing was spent.".to_string(), false);
    for how in [Stop::Deny, Stop::Withdraw] {
        // Released by an Approve (and picked up) while the stop waited.
        let mut running = meshy_job("running", json!({}));
        let err = mark_stopped(&mut running, (CancelMode::Free, how), say())
            .expect_err("a released send is not denied");
        assert!(
            err.to_string().contains("not waiting for approval"),
            "{how:?}: {err}"
        );
        assert_eq!(running.job.state, JobState::Running, "{how:?}");

        // Still waiting for approval: it is stopped.
        let mut waiting = meshy_job("approval", json!({}));
        mark_stopped(&mut waiting, (CancelMode::Free, how), say()).expect("stopped");
        assert_eq!(waiting.job.state, JobState::Cancelled, "{how:?}");
        assert_eq!(waiting.job.denied, how == Stop::Deny, "{how:?}");
    }
    // A Cancel still ends a running job.
    let mut running = meshy_job("running", json!({}));
    mark_stopped(&mut running, (CancelMode::Free, Stop::Cancel), say()).expect("cancelled");
    assert_eq!(running.job.state, JobState::Cancelled);
}
