//! The steps of a Tripo Studio send as its agent reports them: each
//! report is checked against the send (order, one task per step, the
//! motions it lists) and recorded with the job.

use super::{
    Reported, StudioError, StudioReport, StudioResult, check_claim, not_studio, plain_id,
    settings_of, state_word,
};
use crate::error::{CoreError, CoreResult};
use crate::jobs::{
    JobKey, JobPhase, JobState, Provider, ProviderJob, ProviderJobs, StudioChain, update_saved,
};
use crate::studio::keys::{Step, idempotency_key};
use crate::studio::settings::motion_name;
use crate::studio::{StudioStep, StudioStepKind, StudioTaskStatus, TripoStudioSettings};
use maquette_base::history::now_ms;

fn phase_of(kind: StudioStepKind) -> JobPhase {
    match kind {
        StudioStepKind::Model => JobPhase::Generate,
        StudioStepKind::Rig => JobPhase::Rig,
        StudioStepKind::Retarget => JobPhase::Animate,
    }
}

/// The phase a run is at from its steps: the latest step, or the upload
/// before any.
pub(super) fn resumed_phase(steps: &[StudioStep]) -> JobPhase {
    steps.last().map_or(JobPhase::Upload, |s| phase_of(s.kind))
}

/// How far the send is, from its steps: each step counts one.
pub(super) fn progress(settings: &TripoStudioSettings, steps: &[StudioStep]) -> f64 {
    let total = 1 + usize::from(settings.rig.is_some()) + settings.animations().len();
    let done: f64 = steps
        .iter()
        .map(|s| match s.status {
            StudioTaskStatus::Success => 1.0,
            StudioTaskStatus::Running => s.progress.unwrap_or(0.0).clamp(0.0, 1.0),
            _ => 0.0,
        })
        .sum();
    // The upload and the download are a little of the bar each.
    (0.05 + 0.9 * done / total as f64).clamp(0.0, 0.95)
}

pub(super) fn step_done(steps: &[StudioStep], kind: StudioStepKind) -> Option<&StudioStep> {
    steps
        .iter()
        .find(|s| s.kind == kind && s.status == StudioTaskStatus::Success)
}

/// The motion of `settings` a retarget report names, as the send listed it.
pub(super) fn motion_of(
    settings: &TripoStudioSettings,
    motion: Option<&str>,
) -> CoreResult<String> {
    let Some(motion) = motion.map(str::trim).filter(|m| !m.is_empty()) else {
        return Err(CoreError::Invalid(
            "A retarget report needs motion: the one this send lists.".to_string(),
        ));
    };
    settings
        .animations()
        .iter()
        .find(|m| *m == motion || motion_name(m) == motion_name(motion))
        .cloned()
        .ok_or_else(|| {
            CoreError::Invalid(format!(
                "This send does not retarget {motion}. It lists: {}.",
                settings.animations().join(", ")
            ))
        })
}

/// Checks a report against the job and records it in `studio`.
fn record(
    job: &ProviderJob,
    studio: &mut StudioChain,
    report: &StudioReport,
    now: f64,
) -> CoreResult<()> {
    let settings = settings_of(job);
    let motion = match report.kind {
        StudioStepKind::Model => None,
        StudioStepKind::Rig => {
            if settings.rig.is_none() {
                return Err(CoreError::Invalid("This send asks for no rig.".to_string()));
            }
            if step_done(&studio.steps, StudioStepKind::Model).is_none() {
                return Err(CoreError::Invalid(
                    "Report the model task's success before the rig.".to_string(),
                ));
            }
            None
        }
        StudioStepKind::Retarget => {
            if step_done(&studio.steps, StudioStepKind::Rig).is_none() {
                return Err(CoreError::Invalid(
                    "Report the rig task's success before a retarget.".to_string(),
                ));
            }
            Some(motion_of(&settings, report.motion.as_deref())?)
        }
    };
    if let Some(model) = &report.model_id {
        plain_id("model id", model)?;
    }
    let makes_model = matches!(report.kind, StudioStepKind::Model | StudioStepKind::Rig);
    if report.status == StudioTaskStatus::Success && makes_model && report.model_id.is_none() {
        return Err(CoreError::Invalid(
            "A task that succeeded hands on its model: pass model_id: the task's result_model_id."
                .to_string(),
        ));
    }
    let key = idempotency_key(
        &job.project,
        &job.id,
        &studio.nonce,
        match (report.kind, motion.as_deref()) {
            (StudioStepKind::Model, _) => Step::Model,
            (StudioStepKind::Rig, _) => Step::Rig,
            (StudioStepKind::Retarget, m) => Step::Retarget(motion_name(m.unwrap_or_default())),
        },
    );
    let existing = studio
        .steps
        .iter_mut()
        .find(|s| s.kind == report.kind && s.motion == motion);
    match existing {
        Some(step) if step.task_id != report.task_id => Err(CoreError::Invalid(format!(
            "This step already has Studio task {}. Recover it by its idempotency key {}; never submit it again.",
            step.task_id, step.key
        ))),
        Some(step) => {
            step.status = report.status;
            step.model_id = report.model_id.clone().or(step.model_id.take());
            step.credits = report.credits.or(step.credits);
            step.progress = report.progress.or(step.progress);
            step.updated_at_ms = now;
            Ok(())
        }
        None => {
            studio.steps.push(StudioStep {
                kind: report.kind,
                motion,
                key,
                task_id: report.task_id.clone(),
                status: report.status,
                model_id: report.model_id.clone(),
                credits: report.credits,
                progress: report.progress,
                updated_at_ms: now,
            });
            Ok(())
        }
    }
}

fn step_message(report: &StudioReport) -> String {
    let what = match report.kind {
        StudioStepKind::Model => "making the model".to_string(),
        StudioStepKind::Rig => "rigging".to_string(),
        StudioStepKind::Retarget => format!(
            "retargeting {}",
            report.motion.as_deref().map_or("a clip", motion_name)
        ),
    };
    match report.status {
        StudioTaskStatus::Running => format!("Tripo Studio is {what}"),
        StudioTaskStatus::Success => format!("Tripo Studio finished {what}"),
        StudioTaskStatus::Failed => format!("Tripo Studio failed {what}"),
        StudioTaskStatus::Cancelled => format!("Tripo Studio cancelled {what}"),
    }
}

impl ProviderJobs {
    /// Records one Studio task of the send the agent holds. On a send
    /// cancelled in Maquette it answers `cancelled` with the tasks still
    /// running, for the agent to cancel in Studio.
    pub fn report_studio(
        &self,
        project: &str,
        id: &str,
        claim: &str,
        report: &StudioReport,
    ) -> StudioResult<Reported> {
        plain_id("task id", report.task_id.trim())?;
        if report.credits.is_some_and(|c| !c.is_finite() || c < 0.0) {
            return Err(CoreError::Invalid("credits cannot be negative.".to_string()).into());
        }
        if report.progress.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
            return Err(CoreError::Invalid("progress goes from 0 to 1.".to_string()).into());
        }
        let report = StudioReport {
            task_id: report.task_id.trim().to_string(),
            ..report.clone()
        };
        self.saves_ready(project)?;
        let key = JobKey::new(project, id);
        let now = now_ms();
        let mut held = None;
        let mut cancel_tasks = Vec::new();
        let mut cancelled = false;
        let changed = update_saved(&self.shared, &key, |stored| {
            if stored.job.provider != Provider::TripoStudio {
                return Err(not_studio(&stored.job));
            }
            cancelled = stored.job.state == JobState::Cancelled;
            if !cancelled && stored.job.state != JobState::Running {
                return Err(CoreError::Invalid(format!(
                    "This send is {}: there is nothing to report.",
                    state_word(stored.job.state)
                )));
            }
            // A cancelled send takes a report from the agent that held it
            // only: a task it made after the cancel still has to reach the
            // ledger, but nobody else may write there.
            if let Err(message) = check_claim(stored, claim) {
                let message = if cancelled {
                    format!(
                        "{} was cancelled in Maquette and you do not hold it, so nothing you report is recorded. Stop, and cancel any Tripo Studio task you started for it.",
                        stored.job.id
                    )
                } else {
                    message
                };
                held = Some(message.clone());
                return Err(CoreError::Invalid(message));
            }
            let job = stored.job.clone();
            let studio = stored.chain.studio.get_or_insert_with(StudioChain::default);
            record(&job, studio, &report, now)?;
            studio.seen_ms = Some(now);
            cancel_tasks = studio
                .steps
                .iter()
                .filter(|s| !s.status.is_over())
                .map(|s| s.task_id.clone())
                .collect();
            let steps = studio.steps.clone();
            if report.kind == StudioStepKind::Model {
                stored.chain.model_task = Some(report.task_id.clone());
            }
            let reported: Vec<f64> = steps.iter().filter_map(|s| s.credits).collect();
            if !reported.is_empty() {
                stored.job.credits = Some(reported.iter().sum());
            }
            stored.job.remote_id = Some(report.task_id.clone());
            if !cancelled {
                let settings = settings_of(&job);
                stored.job.phase = Some(phase_of(report.kind));
                stored.job.progress = stored.job.progress.max(progress(&settings, &steps));
                stored.job.message = Some(step_message(&report));
            }
            Ok(())
        });
        if let Err(err) = changed {
            return Err(held.map_or(StudioError::Core(err), StudioError::Held));
        }
        Ok(Reported {
            job: self.job(project, id)?,
            cancelled,
            cancel_tasks: if cancelled { cancel_tasks } else { Vec::new() },
        })
    }
}
