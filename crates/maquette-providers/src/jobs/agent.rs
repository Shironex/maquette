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
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

mod clips;
mod deliver;
mod steps;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_clips;
#[cfg(test)]
mod tests_faces;
#[cfg(test)]
mod tests_gate;
#[cfg(test)]
mod tests_gate2;

pub use clips::{ClipOutcome, ClipStatus, StudioClip};
use steps::{progress, resumed_phase};

use super::{
    JobKey, JobState, Provider, ProviderJob, ProviderJobs, Stored, StudioChain, touch_asset,
    update_saved,
};
use crate::error::{CoreError, CoreResult};
use crate::studio::args::{StudioPlan, plan};
use crate::studio::keys::new_nonce;
use crate::studio::{StudioStepKind, StudioTaskStatus, TripoStudioSettings};
use maquette_base::history::now_ms;
use maquette_model::assets::AssetStatus;

/// How long a claim holds without a word from its agent before another
/// agent may take the send over.
pub const STALE_CLAIM_MS: f64 = 10.0 * 60_000.0;
/// The largest GLB a delivery takes.
pub(super) const MAX_DELIVERY_BYTES: u64 = 1024 * 1024 * 1024;
/// The largest clip file a delivery takes: a skeleton and its keys, no mesh
/// or texture, so a few megabytes at most. Matches the limit the clips are
/// unpacked and merged within (`maquette_glb::add_clips::MAX_CLIP_BYTES`).
pub(super) const MAX_CLIP_FILE_BYTES: u64 = maquette_glb::add_clips::MAX_CLIP_BYTES as u64;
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

pub(super) type StudioResult<T> = Result<T, StudioError>;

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
    /// Every clip the send asked for, and whether it arrived.
    pub clips: Vec<ClipOutcome>,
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

/// What a failure reason must not carry into `providers.json`, which
/// syncs between computers: a link, or a piece of a signed one.
const SECRET_MARKS: [&str; 7] = [
    "://",
    "x-amz-",
    "x-goog-",
    "signature=",
    "sig=",
    "token=",
    "access_key",
];

/// The reason an agent gave for a failure, kept to one line of at most
/// [`MAX_REASON`] characters, with every word that looks like a link or a
/// signed query (`https://`, `X-Amz-`, `Signature=`, `token=`) replaced:
/// Studio's download links are signed and grant access to a person's files.
pub(super) fn clean_reason(reason: &str) -> String {
    let words: Vec<&str> = reason
        .split_whitespace()
        .map(|word| {
            let lower = word.to_ascii_lowercase();
            if SECRET_MARKS.iter().any(|mark| lower.contains(mark)) {
                "[link removed]"
            } else {
                word
            }
        })
        .collect();
    words.join(" ").chars().take(MAX_REASON).collect()
}

pub(super) fn plain_id(what: &str, id: &str) -> CoreResult<()> {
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

pub(super) fn not_studio(job: &ProviderJob) -> CoreError {
    CoreError::Invalid(format!(
        "{} is a {} send, not a Tripo Studio one.",
        job.id,
        job.provider.label()
    ))
}

pub(super) fn state_word(state: JobState) -> &'static str {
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
pub(super) fn settings_of(job: &ProviderJob) -> TripoStudioSettings {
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
pub(super) fn check_claim(stored: &Stored, claim: &str) -> Result<(), String> {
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

    /// Refuses a call about a send of `project` while saving its records is
    /// paused (see `store::unwritable`), so the agent stops and says so
    /// instead of running a send whose reports never reach the disk.
    fn saves_ready(&self, project: &str) -> StudioResult<()> {
        Ok(self.ensure_saves(project)?)
    }

    /// The Studio calls of a Tripo Studio job, its refs as absolute paths
    /// and its keys made from `nonce`, the one saved with the send.
    fn studio_plan(&self, job: &ProviderJob, nonce: &str) -> CoreResult<StudioPlan> {
        let workspace = self
            .shared
            .workspace()
            .ok_or_else(|| CoreError::Unavailable("Open a workspace first.".to_string()))?;
        let dir = workspace.project_dir(&job.project)?;
        let images: Vec<PathBuf> = job.images.iter().map(|i| dir.join(i)).collect();
        Ok(plan(
            &job.project,
            &job.id,
            nonce,
            &settings_of(job),
            &images,
            &job.views,
        ))
    }

    /// Hands the Tripo Studio send `id` of `project` to the calling agent.
    /// Refused while another agent holds it and was heard from in the last
    /// [`STALE_CLAIM_MS`], unless `takeover`.
    pub fn claim_studio(&self, project: &str, id: &str, takeover: bool) -> StudioResult<Claimed> {
        self.saves_ready(project)?;
        let key = JobKey::new(project, id);
        let now = now_ms();
        let claim = token(&key);
        let mut held = None;
        let mut took_over = false;
        let mut nonce = String::new();
        let budget = self
            .shared
            .workspace()
            .map_or(0, |w| w.config.budgets.tris_per_model);
        let changed = update_saved(&self.shared, &key, |stored| {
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
            // A send made before adaptive face limits were filled in asks
            // for the budget too, unless its model task already went out.
            // On a takeover the old agent's model call may have gone out
            // without being reported (`model_sent` false), so the saved
            // face limit can then differ from what the task used. That is
            // only the figure shown: the task keeps the limit it was made
            // with, and its idempotency key does not cover the arguments.
            let model_sent = stored.chain.studio.as_ref().is_some_and(|s| {
                s.steps
                    .iter()
                    .any(|step| step.kind == StudioStepKind::Model)
            });
            let settings = settings_of(&stored.job);
            if !model_sent && settings.face_limit == 0 {
                stored.job.tripo_studio = Some(settings.with_budget(budget));
            }
            let studio = stored.chain.studio.get_or_insert_with(StudioChain::new);
            if studio.nonce.is_empty() {
                studio.nonce = new_nonce();
            }
            nonce.clone_from(&studio.nonce);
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
        let plan = self.studio_plan(&job, &nonce)?;
        Ok(Claimed {
            job,
            claim,
            took_over,
            plan,
        })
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
        let reason = clean_reason(reason);
        if credits.is_some_and(|c| !c.is_finite() || c < 0.0) {
            return Err(CoreError::Invalid("credits cannot be negative.".to_string()).into());
        }
        self.saves_ready(project)?;
        let key = JobKey::new(project, id);
        let mut held = None;
        let mut asset = String::new();
        let changed = update_saved(&self.shared, &key, |stored| {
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
