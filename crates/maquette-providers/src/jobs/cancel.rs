//! Cancel and Deny: what stopping a job costs, and asking Meshy to call
//! off a task that has not started.

use std::sync::Arc;

use super::{
    CancelMode, JobKey, JobState, Provider, ProviderJob, ProviderJobs, Stored, api_key,
    cancel_mode, no_job, pump, settle, update,
};
use crate::error::{CoreError, CoreResult};
use crate::http::{Api, ApiError, StopFlag};
use crate::meshy::{self, Meshy};
use crate::presets::ProviderId;
use maquette_base::history::now_ms;

/// Why a job stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    /// Cancel, from the app's queue or an agent.
    Cancel,
    /// A person turned down a send that waited for approval.
    Deny,
    /// The agent that asked took back its own send before anyone answered.
    Withdraw,
}

/// The message of a send the agent withdrew before it was approved.
pub(super) const WITHDRAWN: &str =
    "Withdrawn by the agent before anyone approved it. Nothing was spent.";

/// What stopping a job in `mode` says, and whether the provider gives the
/// credits back. It does only for a model task it called off before it
/// started: a job that already has its model task on the provider (a
/// resumed one, or a Meshy chain at its rig step) has spent them.
pub(super) fn stopped(mode: CancelMode, how: Stop, stored: &Stored) -> (String, bool) {
    let has_model = stored.chain.model_task.is_some();
    let message = match mode {
        CancelMode::Free if how == Stop::Deny => "Denied in Maquette. Nothing was spent.",
        CancelMode::Free if how == Stop::Withdraw => WITHDRAWN,
        CancelMode::Free if has_model => {
            "Cancelled. The provider already has this model's task, so its credits are spent."
        }
        CancelMode::Free => "Cancelled. Nothing was spent.",
        CancelMode::StopWaiting => "Stopped waiting for this model.",
        CancelMode::Provider if stored.chain.rig_task.is_some() => {
            "Cancelled the rig before Meshy started it. The model's credits are spent."
        }
        CancelMode::Provider => "Cancelled before Meshy started it. Meshy refunds the credits.",
        CancelMode::Agent if has_model => {
            "Cancelled. The agent cancels its Tripo Studio task on its next report; a task Studio \
             already finished is spent."
        }
        CancelMode::Agent => {
            "Cancelled. The agent stops on its next report and cancels any Tripo Studio task it \
             started."
        }
        CancelMode::None => "Cancelled.",
    };
    let refunded = mode == CancelMode::Provider && stored.chain.rig_task.is_none();
    (message.to_string(), refunded)
}

/// Ends the job as stopped, from the state it is in under the jobs lock.
/// The state the cancel read earlier may be gone by now: a delivery that
/// landed the model in the Inbox, or a failure, must not be overwritten.
/// A Tripo Studio send an agent claimed in between is cancelled as the
/// running send it now is.
pub(super) fn mark_stopped(
    stored: &mut Stored,
    (mode, how): (CancelMode, Stop),
    (message, refunded): (String, bool),
) -> CoreResult<()> {
    if !stored.job.state.is_active() {
        return Err(CoreError::Invalid("This job is already over.".to_string()));
    }
    // A Deny or a Withdraw is only for a send still waiting for approval:
    // one an Approve released in between is running, and "nothing was
    // spent" would be false of it.
    if how != Stop::Cancel && stored.job.state != JobState::Approval {
        return Err(CoreError::Invalid(
            "This send is not waiting for approval any more.".to_string(),
        ));
    }
    let now_mode = cancel_mode(stored);
    let (message, refunded) = if stored.job.provider == Provider::TripoStudio && now_mode != mode {
        stopped(now_mode, how, stored)
    } else {
        (message, refunded)
    };
    stored.job.state = JobState::Cancelled;
    stored.chain.refunded = refunded;
    stored.job.finished_at_ms = Some(now_ms());
    stored.job.message = Some(message);
    stored.job.denied = how == Stop::Deny;
    Ok(())
}

impl ProviderJobs {
    /// Cancels the job `id` of `project` where that is still possible, and
    /// says plainly when it is not. Meshy is asked over the network, so
    /// call it off the UI thread.
    pub fn cancel(&self, project: &str, id: &str) -> CoreResult<ProviderJob> {
        self.stop_job(&JobKey::new(project, id), Stop::Cancel)
    }

    /// Turns down a send an agent asked for. Nothing was sent, so nothing
    /// is spent.
    pub fn deny(&self, project: &str, id: &str) -> CoreResult<ProviderJob> {
        self.stop_job(&JobKey::new(project, id), Stop::Deny)
    }

    /// Takes back a send an agent asked for, while it still waits for
    /// approval. Nothing was sent, so nothing is spent, and it is not a
    /// person's no: the job is cancelled, not denied.
    pub fn withdraw(&self, project: &str, id: &str) -> CoreResult<ProviderJob> {
        self.stop_job(&JobKey::new(project, id), Stop::Withdraw)
    }

    fn stop_job(&self, key: &JobKey, how: Stop) -> CoreResult<ProviderJob> {
        // Refused while saving is paused: the change would reach memory and
        // skip the file, and a Meshy cancel would be sent for nothing.
        self.ensure_saves(&key.project)?;
        let (stored, stop) = {
            let jobs = self.shared.jobs();
            let entry = jobs
                .iter()
                .find(|e| e.is(&key.project, &key.id))
                .ok_or_else(|| no_job(&key.project, &key.id))?;
            (entry.stored.clone(), Arc::clone(&entry.stop))
        };
        if how != Stop::Cancel && stored.job.state != JobState::Approval {
            return Err(CoreError::Invalid(
                "This send is not waiting for approval.".to_string(),
            ));
        }
        let mode = cancel_mode(&stored);
        match mode {
            CancelMode::Provider => {
                // Marked first, so a poll that sees CANCELED does not fail it.
                self.mark_cancelled(key, true);
                if let Err(err) = self.cancel_meshy(&stored) {
                    self.mark_cancelled(key, false);
                    return Err(err);
                }
            }
            CancelMode::None => {
                return Err(CoreError::Invalid(match (stored.job.provider, stored.job.state) {
                    (Provider::Tripo, JobState::Running) => {
                        "Tripo cannot cancel a task once it is sent, so this one will finish and \
                         arrive in the Inbox. The credits are spent."
                            .to_string()
                    }
                    (_, JobState::Running) => {
                        "The model is downloading and will be in the Inbox in a moment.".to_string()
                    }
                    _ => "This job is already over.".to_string(),
                }));
            }
            CancelMode::Free | CancelMode::StopWaiting | CancelMode::Agent => {}
        }
        let (message, refunded) = stopped(mode, how, &stored);
        self.mark_cancelled(key, true);
        stop.stop();
        let changed = update(&self.shared, key, true, |stored| {
            mark_stopped(stored, (mode, how), (message, refunded))
        });
        if let Err(err) = changed {
            // Nothing was stopped: the job moved on while the cancel waited.
            self.mark_cancelled(key, false);
            return Err(err);
        }
        let job = self.job(&key.project, &key.id)?;
        if how != Stop::Cancel {
            settle::put_back(&self.shared, &job.project, &job.asset);
        }
        settle::settle_asset(&self.shared, &job.project, &job.asset);
        pump(&self.shared);
        Ok(job)
    }

    fn mark_cancelled(&self, key: &JobKey, cancelled: bool) {
        let mut jobs = self.shared.jobs();
        if let Some(entry) = jobs.iter_mut().find(|e| e.is(&key.project, &key.id)) {
            entry.cancelled = cancelled;
        }
    }

    fn cancel_meshy(&self, stored: &Stored) -> CoreResult<()> {
        let key = api_key(&self.shared, ProviderId::Meshy)?;
        let options = &self.shared.options;
        let api = Api::new(
            meshy::SERVICE,
            &options.endpoints.meshy,
            &key,
            options.meshy,
        )
        .map_err(|e| CoreError::Unavailable(e.message(meshy::SERVICE)))?;
        let stop = StopFlag::default();
        let client = Meshy {
            api: &api,
            stop: &stop,
        };
        let (kind, task) = match (&stored.chain.rig_task, &stored.chain.model_task) {
            (Some(rig), _) => (meshy::Kind::Rigging, rig.clone()),
            (None, Some(model)) => (
                stored
                    .chain
                    .meshy_kind
                    .as_deref()
                    .and_then(meshy::Kind::from_path)
                    .unwrap_or(meshy::Kind::Image),
                model.clone(),
            ),
            (None, None) => {
                return Err(CoreError::Invalid(
                    "The request is on its way to Meshy. Try again in a moment.".to_string(),
                ));
            }
        };
        client.cancel(kind, &task).map_err(|e| match e {
            ApiError::Conflict(message) => CoreError::Invalid(message),
            other => CoreError::Unavailable(other.message(meshy::SERVICE)),
        })
    }
}
