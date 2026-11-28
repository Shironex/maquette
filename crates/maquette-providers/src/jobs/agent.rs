//! Tripo Studio sends as an agent runs them. A send waits for an agent
//! (`WaitingForAgent`); an agent claims it and gets a token, the calls to
//! make and their idempotency keys; it reports each Studio task as it
//! goes, delivers the GLB it downloaded, or fails the send with a reason.
//!
//! One agent holds a send at a time: every report, delivery and failure
//! passes the token back. A claim with no word from its agent for
//! [`STALE_CLAIM_MS`] may be taken over, and after a restart the send waits
//! for a claim again. Either way the tasks already reported stay with the
//! job, and the keys are the same, so the next agent recovers them by key
//! instead of paying again.

use std::collections::hash_map::RandomState;
use std::fmt;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::records::write_inbox;
use super::{
    JobKey, JobPhase, JobState, Provider, ProviderJob, ProviderJobs, Stored, StudioChain, is_glb,
    touch_asset, update,
};
use crate::error::{CoreError, CoreResult};
use crate::presets::PresetVariant;
use crate::studio::args::{StudioPlan, plan};
use crate::studio::keys::{Step, idempotency_key};
use crate::studio::settings::motion_name;
use crate::studio::{StudioStep, StudioStepKind, StudioTaskStatus, TripoStudioSettings};
use maquette_base::history::now_ms;
use maquette_model::assets::{AssetKind, AssetStatus};

/// How long a claim holds without a word from its agent before another
/// agent may take the send over.
pub const STALE_CLAIM_MS: f64 = 10.0 * 60_000.0;
/// The largest GLB a delivery takes.
pub(super) const MAX_DELIVERY_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_ID: usize = 64;
const MAX_REASON: usize = 600;

/// Why an agent's call about a Tripo Studio send was refused.
#[derive(Debug)]
pub enum StudioError {
    /// Another agent holds the send.
    Held(String),
    Core(CoreError),
}

impl fmt::Display for StudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Held(message) => f.write_str(message),
            Self::Core(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for StudioError {}

impl From<CoreError> for StudioError {
    fn from(err: CoreError) -> Self {
        Self::Core(err)
    }
}

type StudioResult<T> = Result<T, StudioError>;

/// What a claim hands the agent.
#[derive(Debug, Clone)]
pub struct Claimed {
    pub job: ProviderJob,
    /// Pass it to every report, delivery and failure.
    pub claim: String,
    /// True when it took the send over from a claim that went quiet (or on
    /// request).
    pub took_over: bool,
    pub plan: StudioPlan,
}

/// One Studio task, as the agent reports it.
#[derive(Debug, Clone, PartialEq)]
pub struct StudioReport {
    pub kind: StudioStepKind,
    /// For a retarget: the motion as the send listed it.
    pub motion: Option<String>,
    pub task_id: String,
    pub status: StudioTaskStatus,
    pub model_id: Option<String>,
    pub credits: Option<f64>,
    /// 0 to 1.
    pub progress: Option<f64>,
}

/// What a report answers.
#[derive(Debug, Clone)]
pub struct Reported {
    pub job: ProviderJob,
    /// The send was cancelled in Maquette: stop, and cancel `cancel_tasks`.
    pub cancelled: bool,
    /// Studio tasks of this send still running, to cancel when cancelled.
    pub cancel_tasks: Vec<String>,
}

/// What a delivery did.
#[derive(Debug, Clone)]
pub struct Delivered {
    pub job: ProviderJob,
    pub inbox_file: String,
    /// True when the GLB came meshopt compressed and was unpacked.
    pub unpacked: bool,
}

fn token(key: &JobKey) -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let mut hasher = RandomState::new().build_hasher();
    hasher.write(key.project.as_bytes());
    hasher.write(key.id.as_bytes());
    hasher.write_u64(now_ms().to_bits());
    hasher.write_u64(COUNT.fetch_add(1, Ordering::Relaxed));
    format!("claim-{:016x}", hasher.finish())
}

fn plain_id(what: &str, id: &str) -> CoreResult<()> {
    let ok = !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(CoreError::Invalid(format!(
            "{id:?} is not a {what}: pass the id Tripo Studio returned."
        )))
    }
}

fn not_studio(job: &ProviderJob) -> CoreError {
    CoreError::Invalid(format!(
        "{} is a {} send, not a Tripo Studio one.",
        job.id,
        job.provider.label()
    ))
}

fn state_word(state: JobState) -> &'static str {
    match state {
        JobState::Approval => "waiting for approval",
        JobState::Queued => "queued",
        JobState::Running => "running",
        JobState::Waiting => "waiting for a model",
        JobState::WaitingForAgent => "waiting for an agent",
        JobState::Inbox => "in the Inbox",
        JobState::Accepted => "accepted",
        JobState::Failed => "failed",
        JobState::Cancelled => "cancelled",
    }
}

/// The settings a Tripo Studio job runs with: its own, or (an older
/// record) what its preset maps to.
fn settings_of(job: &ProviderJob) -> TripoStudioSettings {
    job.tripo_studio.clone().unwrap_or_else(|| {
        TripoStudioSettings::from_preset(
            &job.tripo
                .clone()
                .unwrap_or_else(crate::presets::TripoPreset::prop),
            job.variant,
        )
    })
}

/// Refuses a call from an agent that does not hold the send.
fn check_claim(stored: &Stored, claim: &str) -> Result<(), String> {
    let holder = stored
        .chain
        .studio
        .as_ref()
        .and_then(|s| s.claim.as_deref());
    match holder {
        Some(held) if held == claim => Ok(()),
        Some(_) => Err(format!(
            "Another agent holds {} now (claim it again with takeover only if that agent is gone). Stop working on it.",
            stored.job.id
        )),
        None => Err(format!(
            "No agent holds {} now: claim it with claim_studio_job first.",
            stored.job.id
        )),
    }
}

fn phase_of(kind: StudioStepKind) -> JobPhase {
    match kind {
        StudioStepKind::Model => JobPhase::Generate,
        StudioStepKind::Rig => JobPhase::Rig,
        StudioStepKind::Retarget => JobPhase::Animate,
    }
}

/// The phase a run is at from its steps: the latest step, or the upload
/// before any.
fn resumed_phase(steps: &[StudioStep]) -> JobPhase {
    steps.last().map_or(JobPhase::Upload, |s| phase_of(s.kind))
}

/// How far the send is, from its steps: each step counts one.
fn progress(settings: &TripoStudioSettings, steps: &[StudioStep]) -> f64 {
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

fn step_done(steps: &[StudioStep], kind: StudioStepKind) -> Option<&StudioStep> {
    steps
        .iter()
        .find(|s| s.kind == kind && s.status == StudioTaskStatus::Success)
}

/// The motion of `settings` a retarget report names, as the send listed it.
fn motion_of(settings: &TripoStudioSettings, motion: Option<&str>) -> CoreResult<String> {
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
            "A task that succeeded hands on its model: pass model_id from task.model_ids."
                .to_string(),
        ));
    }
    let key = idempotency_key(
        &job.project,
        &job.id,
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
    /// The Tripo Studio sends an agent can take: waiting for one, or held
    /// by one. `project` narrows them to one project.
    pub fn studio_jobs(&self, project: Option<&str>) -> Vec<ProviderJob> {
        self.list(project)
            .into_iter()
            .filter(|j| j.provider == Provider::TripoStudio)
            .filter(|j| matches!(j.state, JobState::WaitingForAgent | JobState::Running))
            .collect()
    }

    /// The Studio calls of a Tripo Studio job, its refs as absolute paths.
    pub fn studio_plan(&self, job: &ProviderJob) -> CoreResult<StudioPlan> {
        let workspace = self
            .shared
            .workspace()
            .ok_or_else(|| CoreError::Unavailable("Open a workspace first.".to_string()))?;
        let dir = workspace.project_dir(&job.project)?;
        let images: Vec<PathBuf> = job.images.iter().map(|i| dir.join(i)).collect();
        Ok(plan(
            &job.project,
            &job.id,
            &settings_of(job),
            &images,
            &job.views,
        ))
    }

    /// Hands the Tripo Studio send `id` of `project` to the calling agent.
    /// Refused while another agent holds it and was heard from in the last
    /// [`STALE_CLAIM_MS`], unless `takeover`.
    pub fn claim_studio(&self, project: &str, id: &str, takeover: bool) -> StudioResult<Claimed> {
        let key = JobKey::new(project, id);
        let now = now_ms();
        let claim = token(&key);
        let mut held = None;
        let mut took_over = false;
        let changed = update(&self.shared, &key, true, |stored| {
            let job = &stored.job;
            if job.provider != Provider::TripoStudio {
                return Err(not_studio(job));
            }
            match job.state {
                JobState::WaitingForAgent => {}
                JobState::Running => {
                    let studio = stored.chain.studio.clone().unwrap_or_default();
                    let fresh = studio.claim.is_some()
                        && studio
                            .seen_ms
                            .is_some_and(|seen| now - seen < STALE_CLAIM_MS);
                    if fresh && !takeover {
                        let message = format!(
                            "Another agent holds {id} and reported less than {} minutes ago. Leave it, or pass takeover only if that agent is gone.",
                            (STALE_CLAIM_MS / 60_000.0) as u32
                        );
                        held = Some(message.clone());
                        return Err(CoreError::Invalid(message));
                    }
                    took_over = true;
                }
                JobState::Approval => {
                    return Err(CoreError::Invalid(
                        "This send waits for a person to approve it in Maquette. Claim it once it is approved.".to_string(),
                    ));
                }
                state => {
                    return Err(CoreError::Invalid(format!(
                        "This send is {}: there is nothing to claim.",
                        state_word(state)
                    )));
                }
            }
            let studio = stored.chain.studio.get_or_insert_with(StudioChain::default);
            studio.claim = Some(claim.clone());
            studio.claimed_at_ms = Some(now);
            studio.seen_ms = Some(now);
            let phase = resumed_phase(&studio.steps);
            let settings = settings_of(&stored.job);
            let done = progress(&settings, &studio.steps);
            let job = &mut stored.job;
            job.state = JobState::Running;
            job.phase = Some(phase);
            job.progress = job.progress.max(done);
            job.started_at_ms.get_or_insert(now);
            job.message = Some("An agent is running it in Tripo Studio".to_string());
            Ok(())
        });
        if let Err(err) = changed {
            return Err(held.map_or(StudioError::Core(err), StudioError::Held));
        }
        let job = self.job(project, id)?;
        touch_asset(
            &self.shared,
            project,
            &job.asset,
            None,
            AssetStatus::Running,
        );
        let plan = self.studio_plan(&job)?;
        Ok(Claimed {
            job,
            claim,
            took_over,
            plan,
        })
    }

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
        let key = JobKey::new(project, id);
        let now = now_ms();
        let mut held = None;
        let mut cancel_tasks = Vec::new();
        let mut cancelled = false;
        let changed = update(&self.shared, &key, true, |stored| {
            if stored.job.provider != Provider::TripoStudio {
                return Err(not_studio(&stored.job));
            }
            cancelled = stored.job.state == JobState::Cancelled;
            if !cancelled {
                if stored.job.state != JobState::Running {
                    return Err(CoreError::Invalid(format!(
                        "This send is {}: there is nothing to report.",
                        state_word(stored.job.state)
                    )));
                }
                if let Err(message) = check_claim(stored, claim) {
                    held = Some(message.clone());
                    return Err(CoreError::Invalid(message));
                }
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

    /// Takes the GLB the agent downloaded for the send it holds into the
    /// inbox: copied (the file is left where it is), unpacked when it is
    /// meshopt compressed so the inbox checks read its geometry, and
    /// written under the job's name, so the usual checks run. A character
    /// is marked as one. `credits` is the agent's figure for the whole
    /// send, when Studio gave one.
    pub fn deliver_studio(
        &self,
        project: &str,
        id: &str,
        claim: &str,
        file: &Path,
        credits: Option<f64>,
    ) -> StudioResult<Delivered> {
        if credits.is_some_and(|c| !c.is_finite() || c < 0.0) {
            return Err(CoreError::Invalid("credits cannot be negative.".to_string()).into());
        }
        let workspace = self
            .shared
            .workspace()
            .ok_or_else(|| CoreError::Unavailable("Open a workspace first.".to_string()))?;
        let stored = self
            .stored(project, id)
            .ok_or_else(|| super::no_job(project, id))?;
        Self::check_delivery(&stored, claim)?;
        let bytes = read_glb(file)?;
        let (bytes, unpacked, note) = match maquette_glb::meshopt::unpack_glb(&bytes) {
            Ok(Some(plain)) => (plain, true, None),
            Ok(None) => (bytes, false, None),
            Err(err) => (
                bytes,
                false,
                Some(format!(
                    " Its meshopt compression could not be unpacked ({err}), so the checks skip its geometry."
                )),
            ),
        };
        let name = write_inbox(&workspace, &stored.job.id, &bytes)?;
        if stored.job.variant == PresetVariant::Character {
            let _ = self.shared.ports.inbox.set_kind(
                &workspace.root,
                &workspace.config,
                &name,
                AssetKind::Character,
            );
        }
        let settings = settings_of(&stored.job);
        let missing: Vec<String> = settings
            .animations()
            .iter()
            .filter(|m| {
                !stored.chain.studio.as_ref().is_some_and(|s| {
                    s.steps.iter().any(|step| {
                        step.kind == StudioStepKind::Retarget
                            && step.motion.as_deref() == Some(m.as_str())
                            && step.status == StudioTaskStatus::Success
                    })
                })
            })
            .map(|m| motion_name(m).to_string())
            .collect();
        let mut message = "In the Inbox, ready for its checks".to_string();
        if !missing.is_empty() {
            message.push_str(&format!(". Without the clips {}", missing.join(", ")));
        }
        message.push_str(note.as_deref().unwrap_or_default());
        let mut held = None;
        let key = JobKey::new(project, id);
        touch_asset(
            &self.shared,
            project,
            &stored.job.asset,
            None,
            AssetStatus::Review,
        );
        let changed = update(&self.shared, &key, true, |stored| {
            // Checked again: a cancel may have come in while the file landed.
            if let Err(err) = Self::check_delivery(stored, claim) {
                if let StudioError::Held(message) = &err {
                    held = Some(message.clone());
                }
                return Err(CoreError::Invalid(err.to_string()));
            }
            let now = now_ms();
            if let Some(studio) = stored.chain.studio.as_mut() {
                studio.claim = None;
                studio.seen_ms = Some(now);
            }
            let job = &mut stored.job;
            job.state = JobState::Inbox;
            job.phase = None;
            job.progress = 1.0;
            job.finished_at_ms = Some(now);
            job.inbox_file = Some(name.clone());
            job.credits = credits.or(job.credits);
            job.message = Some(message.clone());
            Ok(())
        });
        if let Err(err) = changed {
            let dir = maquette_model::sends::inbox_dir(&workspace.root, &workspace.config);
            let _ = fs::remove_file(dir.join(&name));
            super::settle::settle_asset(&self.shared, project, &stored.job.asset);
            return Err(held.map_or(StudioError::Core(err), StudioError::Held));
        }
        Ok(Delivered {
            job: self.job(project, id)?,
            inbox_file: name,
            unpacked,
        })
    }

    /// Whether the send the agent holds can take its model now.
    fn check_delivery(stored: &Stored, claim: &str) -> StudioResult<()> {
        let job = &stored.job;
        if job.provider != Provider::TripoStudio {
            return Err(not_studio(job).into());
        }
        if job.state != JobState::Running {
            return Err(CoreError::Invalid(format!(
                "This send is {}, so it takes no model. Cancel any Studio task still running for it.",
                state_word(job.state)
            ))
            .into());
        }
        check_claim(stored, claim).map_err(StudioError::Held)?;
        let steps = stored
            .chain
            .studio
            .as_ref()
            .map(|s| s.steps.as_slice())
            .unwrap_or_default();
        if step_done(steps, StudioStepKind::Model).is_none() {
            return Err(CoreError::Invalid(
                "Report the model task's success (with its model_id) before delivering."
                    .to_string(),
            )
            .into());
        }
        if settings_of(job).rig.is_some() && step_done(steps, StudioStepKind::Rig).is_none() {
            return Err(CoreError::Invalid(
                "This send asks for a rig: report the rig task's success before delivering the rigged model.".to_string(),
            )
            .into());
        }
        Ok(())
    }

    /// Ends the send the agent holds as failed, with its reason. Nothing is
    /// written to the credits ledger when no Studio task was reported.
    pub fn fail_studio(
        &self,
        project: &str,
        id: &str,
        claim: &str,
        reason: &str,
        credits: Option<f64>,
    ) -> StudioResult<ProviderJob> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(CoreError::Invalid("Say why it failed.".to_string()).into());
        }
        let reason: String = reason.chars().take(MAX_REASON).collect();
        if credits.is_some_and(|c| !c.is_finite() || c < 0.0) {
            return Err(CoreError::Invalid("credits cannot be negative.".to_string()).into());
        }
        let key = JobKey::new(project, id);
        let mut held = None;
        let mut asset = String::new();
        let changed = update(&self.shared, &key, true, |stored| {
            if stored.job.provider != Provider::TripoStudio {
                return Err(not_studio(&stored.job));
            }
            if stored.job.state != JobState::Running {
                return Err(CoreError::Invalid(format!(
                    "This send is {}: there is nothing to fail.",
                    state_word(stored.job.state)
                )));
            }
            if let Err(message) = check_claim(stored, claim) {
                held = Some(message.clone());
                return Err(CoreError::Invalid(message));
            }
            let now = now_ms();
            if let Some(studio) = stored.chain.studio.as_mut() {
                studio.claim = None;
                studio.seen_ms = Some(now);
            }
            asset.clone_from(&stored.job.asset);
            let job = &mut stored.job;
            job.state = JobState::Failed;
            job.phase = None;
            job.finished_at_ms = Some(now);
            job.credits = credits.or(job.credits);
            job.message = Some(format!("Tripo Studio: {reason}"));
            Ok(())
        });
        if let Err(err) = changed {
            return Err(held.map_or(StudioError::Core(err), StudioError::Held));
        }
        touch_asset(&self.shared, project, &asset, None, AssetStatus::Failed);
        Ok(self.job(project, id)?)
    }
}

/// Reads the GLB an agent delivers: a local `.glb` file, nothing else.
fn read_glb(file: &Path) -> CoreResult<Vec<u8>> {
    let is_glb_name = file
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("glb"));
    if !is_glb_name {
        return Err(CoreError::Invalid(format!(
            "{} is not a .glb file. Download the model_url GLB to a local file and pass its path.",
            file.display()
        )));
    }
    let meta = fs::metadata(file).map_err(|e| CoreError::io(file, e))?;
    if !meta.is_file() {
        return Err(CoreError::Invalid(format!(
            "{} is not a file.",
            file.display()
        )));
    }
    if meta.len() > MAX_DELIVERY_BYTES {
        return Err(CoreError::Invalid(format!(
            "{} is over 1 GB, more than a delivery takes.",
            file.display()
        )));
    }
    let bytes = fs::read(file).map_err(|e| CoreError::io(file, e))?;
    if !is_glb(&bytes) {
        return Err(CoreError::Invalid(format!(
            "{} is not a GLB (it does not start with glTF). Download it again.",
            file.display()
        )));
    }
    Ok(bytes)
}
