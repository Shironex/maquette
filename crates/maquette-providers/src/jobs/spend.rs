//! Writing a job into the credits ledger as it spends: a `sent` line once
//! its first task exists on the provider, a `settled` line when it ends.
//! Jobs that never reached the provider (denied, cancelled for free) spend
//! nothing and are not written. By hand sends are written as subscription
//! spend: a `sent` line with the site's estimate when the handoff is
//! written, a `settled` line when the model comes back (or 0 when you stop
//! waiting).
//!
//! Tripo Studio sends are subscription spend too: a `sent` line once the
//! agent reports the model task, a `settled` line when the model is
//! delivered (with the agent's figure when it gave one, else the reference
//! estimate) or the send fails or is cancelled. A send that ends before any
//! Studio task was reported writes nothing: nothing was charged.
//!
//! A cancelled Studio send can still hear from its agent, which may have
//! made tasks the cancel never saw. A first report after the cancel writes
//! the `sent` line and its `settled` line together, so no line is left
//! pending for good; a later report that more of the send finished (the
//! model task succeeded after all) writes a corrected `settled` line, since
//! Studio keeps the credits of a task it finished.

use super::{JobState, Provider, Shared, Stored};
use crate::ledger::{self, LedgerLine, LineEvent, SpendOutcome};
use crate::studio::{StudioStepKind, StudioTaskStatus};
use maquette_base::history::now_ms;

/// What a job looked like before a change, to tell what the change did.
pub(super) struct Before {
    task: bool,
    over: bool,
    /// Tripo Studio: what the finished steps cost, and the credits the
    /// agent reported, so a later change to either is seen.
    spent: f64,
    credits: Option<f64>,
}

fn over(state: JobState) -> bool {
    matches!(
        state,
        JobState::Inbox | JobState::Accepted | JobState::Failed | JobState::Cancelled
    )
}

pub(super) fn before(stored: &Stored) -> Before {
    Before {
        task: stored.chain.model_task.is_some(),
        over: over(stored.job.state),
        spent: studio_spent(stored),
        credits: stored.job.credits,
    }
}

/// The ledger line a change calls for, if any.
pub(super) fn line(before: &Before, after: &Stored, at_ms: f64) -> Option<LedgerLine> {
    match after.job.provider {
        Provider::ByHand => return by_hand_settled(before, after, at_ms),
        Provider::TripoStudio => return studio_line(before, after, at_ms),
        Provider::Tripo | Provider::Meshy => {}
    }
    let job = &after.job;
    let service = job.provider.service()?;
    let task = after.chain.model_task.clone()?;
    let (event, outcome) = if !before.over && over(job.state) {
        let outcome = match job.state {
            JobState::Inbox | JobState::Accepted => SpendOutcome::Succeeded,
            // Only a model task the provider called off gives the credits
            // back; one cancelled later (a resumed job, the rig step) is spent.
            JobState::Cancelled if after.chain.refunded => SpendOutcome::Refunded,
            JobState::Cancelled => SpendOutcome::Cancelled,
            _ => SpendOutcome::Failed,
        };
        (LineEvent::Settled, outcome)
    } else if !before.task {
        (LineEvent::Sent, SpendOutcome::Pending)
    } else {
        return None;
    };
    let mut line = LedgerLine::new(event, at_ms, outcome);
    line.project.clone_from(&job.project);
    line.job.clone_from(&job.id);
    line.asset.clone_from(&job.asset);
    line.asset_name.clone_from(&job.asset_name);
    line.service = service;
    line.task = Some(task);
    line.summary = job.summary();
    line.estimate = job.estimate.or_else(|| job.estimate());
    line.credits = job.credits;
    line.redo_of.clone_from(&job.redo_of);
    line.via_agent = job.via_agent;
    Some(line)
}

/// The ledger lines a change calls for: one, two for a Tripo Studio send
/// first heard from after it was cancelled, or none.
pub(super) fn lines(before: &Before, after: &Stored, at_ms: f64) -> Vec<LedgerLine> {
    if after.job.provider == Provider::TripoStudio
        && after.job.state == JobState::Cancelled
        && before.over
    {
        return after_cancel(before, after, at_ms);
    }
    line(before, after, at_ms).into_iter().collect()
}

/// The estimate of what a Tripo Studio send that did not succeed has
/// spent: the model once its task succeeded, the rig once that did.
fn studio_spent(after: &Stored) -> f64 {
    let Some(settings) = &after.job.tripo_studio else {
        return 0.0;
    };
    let steps = after
        .chain
        .studio
        .as_ref()
        .map(|c| c.steps.as_slice())
        .unwrap_or_default();
    let done = |kind: StudioStepKind| {
        steps
            .iter()
            .any(|s| s.kind == kind && s.status == StudioTaskStatus::Success)
    };
    let cost = settings.cost();
    let mut spent = 0.0;
    if done(StudioStepKind::Model) {
        spent += cost.model_only().credits();
    }
    if cost.rig && done(StudioStepKind::Rig) {
        spent += cost.credits() - cost.model_only().credits();
    }
    spent
}

/// A Tripo Studio line: subscription spend, keyed by its model task.
fn studio_base(
    after: &Stored,
    task: String,
    (event, outcome): (LineEvent, SpendOutcome),
    (estimate, credits): (Option<f64>, Option<f64>),
    at_ms: f64,
) -> LedgerLine {
    let job = &after.job;
    let mut line = LedgerLine::subscription(event, at_ms, outcome);
    line.project.clone_from(&job.project);
    line.job.clone_from(&job.id);
    line.asset.clone_from(&job.asset);
    line.asset_name.clone_from(&job.asset_name);
    line.service = job.service;
    line.task = Some(task);
    line.summary = job.summary();
    line.estimate = estimate;
    line.credits = credits;
    line.redo_of.clone_from(&job.redo_of);
    line.via_agent = job.via_agent;
    line
}

fn studio_line(before: &Before, after: &Stored, at_ms: f64) -> Option<LedgerLine> {
    let job = &after.job;
    let task = after.chain.model_task.clone()?;
    let full = job.estimate.or_else(|| job.estimate());
    let (event, outcome, estimate, credits) = if !before.over && over(job.state) {
        match job.state {
            JobState::Inbox | JobState::Accepted => (
                LineEvent::Settled,
                SpendOutcome::Succeeded,
                full,
                job.credits,
            ),
            JobState::Cancelled => {
                let spent = studio_spent(after);
                (
                    LineEvent::Settled,
                    SpendOutcome::Cancelled,
                    Some(spent),
                    job.credits,
                )
            }
            _ => {
                let spent = studio_spent(after);
                let credits = job.credits.or((spent > 0.0).then_some(spent));
                (
                    LineEvent::Settled,
                    SpendOutcome::Failed,
                    Some(spent),
                    credits,
                )
            }
        }
    } else if !before.task {
        (LineEvent::Sent, SpendOutcome::Pending, full, None)
    } else {
        return None;
    };
    Some(studio_base(
        after,
        task,
        (event, outcome),
        (estimate, credits),
        at_ms,
    ))
}

fn differs(a: f64, b: f64) -> bool {
    (a - b).abs() > 1e-9
}

/// The lines for a report that reached a Tripo Studio send already
/// cancelled. The first word of a task that the cancel never saw writes its
/// `sent` line and settles it at once, as cancelled with what is known to
/// be spent. After that, a report that more finished (or that gave credits)
/// writes the settlement again, corrected: a task Studio finished is spent.
fn after_cancel(before: &Before, after: &Stored, at_ms: f64) -> Vec<LedgerLine> {
    let Some(task) = after.chain.model_task.clone() else {
        return Vec::new();
    };
    let job = &after.job;
    let spent = studio_spent(after);
    let first = !before.task;
    let credits_changed = match (before.credits, job.credits) {
        (Some(a), Some(b)) => differs(a, b),
        (None, None) => false,
        _ => true,
    };
    if !first && !differs(before.spent, spent) && !credits_changed {
        return Vec::new();
    }
    let mut lines = Vec::new();
    if first {
        let full = job.estimate.or_else(|| job.estimate());
        lines.push(studio_base(
            after,
            task.clone(),
            (LineEvent::Sent, SpendOutcome::Pending),
            (full, None),
            at_ms,
        ));
    }
    lines.push(studio_base(
        after,
        task,
        (LineEvent::Settled, SpendOutcome::Cancelled),
        (Some(spent), job.credits),
        at_ms,
    ));
    lines
}

/// A By hand line, for sends whose card carries the site's estimate (older
/// handoffs do not, and stay out of the ledger).
fn by_hand_line(
    after: &Stored,
    event: LineEvent,
    at_ms: f64,
    outcome: SpendOutcome,
) -> Option<LedgerLine> {
    let job = &after.job;
    let card = job.card.as_ref()?;
    let estimate = card.credits?;
    let mut line = LedgerLine::subscription(event, at_ms, outcome);
    line.project.clone_from(&job.project);
    line.job.clone_from(&job.id);
    line.asset.clone_from(&job.asset);
    line.asset_name.clone_from(&job.asset_name);
    line.service = job.service;
    line.summary = format!(
        "By hand on the {} site, {}",
        job.service.label(),
        card.credits_note.as_deref().unwrap_or("one model")
    );
    line.estimate = Some(estimate);
    line.redo_of.clone_from(&job.redo_of);
    line.via_agent = job.via_agent;
    Some(line)
}

/// The `sent` line of a By hand send, written with its handoff.
pub(super) fn by_hand_sent(after: &Stored, at_ms: f64) -> Option<LedgerLine> {
    by_hand_line(after, LineEvent::Sent, at_ms, SpendOutcome::Pending)
}

/// A By hand send settles when its model is imported; stopped, it cost
/// nothing that Maquette can know of.
fn by_hand_settled(before: &Before, after: &Stored, at_ms: f64) -> Option<LedgerLine> {
    if before.over || !over(after.job.state) {
        return None;
    }
    let (outcome, credits) = match after.job.state {
        JobState::Inbox | JobState::Accepted => (SpendOutcome::Succeeded, None),
        JobState::Cancelled => (SpendOutcome::Cancelled, Some(0.0)),
        _ => (SpendOutcome::Failed, Some(0.0)),
    };
    let mut line = by_hand_line(after, LineEvent::Settled, at_ms, outcome)?;
    line.credits = credits;
    Some(line)
}

fn append(shared: &Shared, line: &LedgerLine) {
    let Some(workspace) = shared.workspace() else {
        return;
    };
    if let Err(err) = ledger::append(&workspace.root, line) {
        tracing::warn!(error = %err, "could not write the credits ledger");
    }
}

/// Appends the line a change calls for. A failed write is logged, never
/// raised: the job itself must go on.
pub(super) fn record(shared: &Shared, before: &Before, after: &Stored) {
    for line in lines(before, after, now_ms()) {
        append(shared, &line);
    }
}

/// Writes a new By hand send's `sent` line.
pub(super) fn record_by_hand(shared: &Shared, stored: &Stored) {
    if let Some(line) = by_hand_sent(stored, now_ms()) {
        append(shared, &line);
    }
}
