//! Provider jobs: one per Send to 3D. Tripo and Meshy jobs run on their
//! own lane (four at a time) and poll until the model is ready, then the
//! GLB goes into the inbox as `<job id>.glb`, linked to its asset. By hand
//! jobs write a handoff folder and wait for the model to come back.
//!
//! Jobs are saved per project in `projects/<p>/providers.json` with every
//! remote task id, so a job sent before the app closed resumes polling the
//! next time the workspace opens instead of paying again.
//!
//! A job is named by its project and its id ([`JobKey`]): ids are numbered
//! per project (see [`ids`]), so every call that means one job takes both.

mod agent;
mod cancel;
mod credits;
mod ids;
#[cfg(test)]
mod key_tests;
mod landed;
#[cfg(test)]
mod load_tests;
mod model;
mod owner;
mod records;
mod remote;
mod request;
mod retexture;
#[cfg(test)]
mod save_tests;
mod send;
mod sends;
mod settle;
mod shared;
mod spend;
mod split;
mod split_bake;
mod split_files;
mod split_remote;
mod store;
#[cfg(test)]
mod tests;
mod worker;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::http::{ApiError, Timing};
use super::meshy;
use super::presets::{MeshyTexture, ProviderId, TripoTextureQuality};
use super::secrets::SecretStore;
use super::tripo;
use crate::error::{CoreError, CoreResult};
use maquette_model::project;
use maquette_model::sends::{SendNotes, SendPorts, SentMaps, SentTo};
use maquette_model::workspace::WorkspaceConfig;

pub use agent::{Claimed, Delivered, Reported, STALE_CLAIM_MS, StudioError, StudioReport};
pub use ids::JobKey;
pub use model::{
    BakeBack, BakeState, CancelMode, InboxLink, JobPhase, JobState, Provider, ProviderEvent,
    ProviderJob, RetextureJob, SplitJob,
};
pub use records::ModelAttached;
pub use request::{BatchFailure, BatchItem, BatchRequest, BatchSent, SendRequest};
pub use retexture::RetextureRequest;
pub use split::{SplitRequest, SplitSource};

use model::{Chain, JobsFile, Stored, StudioChain};
use shared::{Entry, Saving, Shared, Workspace};
use store::{
    ensure_loaded, ensure_writable, load_project, no_job, persist, touch_asset, touch_in, update,
    update_in, update_saved, update_with,
};
use worker::pump;

pub const JOBS_FILE: &str = "providers.json";
/// The version of `providers.json`. Not raised for the Tripo Studio records:
/// their fields are optional and left out of every other record, so an older
/// Maquette still reads a file that holds no Studio send, and only one that
/// does (the new `tripo-studio` and `waiting-for-agent` names) is unreadable
/// to it. A raised version would lock the older ones out of the files that
/// hold none, and would not stop them overwriting the file they cannot read.
/// This build keeps such a file as it is instead (see `store::unwritable`),
/// and until a reopen when it could not load it.
const FILE_VERSION: u32 = 1;
/// Provider jobs running at once, across projects.
pub const LANE_LIMIT: usize = 4;
/// Finished jobs kept per project for the queue.
const KEEP_FINISHED: usize = 60;
const MAX_IMAGES: usize = 4;
/// The most assets one batch sends.
pub const MAX_BATCH: usize = 24;

/// What a send's settings say about the model it asked for.
pub fn send_notes(job: &ProviderJob) -> SendNotes {
    let tripo = job
        .tripo
        .as_ref()
        .filter(|_| job.service == ProviderId::Tripo);
    let meshy = job
        .meshy
        .as_ref()
        .filter(|_| job.service == ProviderId::Meshy);
    let studio = job
        .tripo_studio
        .as_ref()
        .filter(|_| job.provider == Provider::TripoStudio);
    let (texture, pbr, large_textures) = match (tripo, meshy) {
        _ if studio.is_some() => studio.map_or((true, true, false), |s| {
            (
                s.texture,
                s.texture && s.pbr,
                s.texture_quality != TripoTextureQuality::Standard,
            )
        }),
        (Some(t), _) => (
            t.texture,
            t.pbr,
            t.texture_quality != TripoTextureQuality::Standard,
        ),
        (None, Some(m)) => (
            m.should_texture,
            m.enable_pbr,
            m.texture_resolution != MeshyTexture::K2,
        ),
        (None, None) => (true, true, false),
    };
    let maps = if !texture {
        SentMaps::NoTexture
    } else if !pbr {
        SentMaps::NoPbr
    } else {
        SentMaps::Any
    };
    let by_hand = job.provider == Provider::ByHand;
    SendNotes {
        maps,
        large_textures: large_textures && texture,
        by_hand_tripo: by_hand && job.service == ProviderId::Tripo,
        sent_to: match job.service {
            ProviderId::Tripo => SentTo::Tripo,
            ProviderId::Meshy => SentTo::Meshy,
        },
        by_hand,
        split: job.split.is_some(),
        retexture_of: None,
    }
}

/// The production API addresses, or a fake server's in tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub tripo: String,
    pub meshy: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            tripo: tripo::BASE_URL.to_string(),
            meshy: meshy::BASE_URL.to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub endpoints: Endpoints,
    pub tripo: Timing,
    pub meshy: Timing,
    pub limit: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            endpoints: Endpoints::default(),
            tripo: Timing::TRIPO,
            meshy: Timing::MESHY,
            limit: LANE_LIMIT,
        }
    }
}

fn cancel_mode(stored: &Stored) -> CancelMode {
    let job = &stored.job;
    match job.state {
        JobState::Approval | JobState::Queued | JobState::WaitingForAgent => CancelMode::Free,
        JobState::Waiting => CancelMode::StopWaiting,
        JobState::Running if job.provider == Provider::TripoStudio => CancelMode::Agent,
        JobState::Running if stored.chain.model_task.is_none() && !stored.chain.sending => {
            CancelMode::Free
        }
        JobState::Running if job.provider == Provider::Meshy => {
            if matches!(job.phase, Some(JobPhase::Download)) {
                CancelMode::None
            } else {
                CancelMode::Provider
            }
        }
        _ => CancelMode::None,
    }
}

fn snapshot(stored: &Stored) -> ProviderJob {
    let mut job = stored.job.clone();
    job.cancel = cancel_mode(stored);
    job.agent = stored
        .chain
        .studio
        .as_ref()
        .filter(|studio| studio.started())
        .map(model::StudioChain::run);
    job
}

pub(crate) fn is_glb(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[..4] == b"glTF"
}

enum Flow {
    Api(ApiError),
    Fail(String),
}

impl From<ApiError> for Flow {
    fn from(error: ApiError) -> Self {
        Self::Api(error)
    }
}

type FlowResult<T> = Result<T, Flow>;

struct Outcome {
    glb: Vec<u8>,
    note: Option<String>,
}

const CLOSED_WHILE_SENDING: &str = "Maquette closed while this job was being sent, so I cannot tell \
     whether it reached the provider. Check its dashboard before sending again, so you do not \
     pay twice.";

/// The service: holds every job of the open workspace.
#[derive(Clone)]
pub struct ProviderJobs {
    shared: Arc<Shared>,
}

impl ProviderJobs {
    /// The jobs reach the inbox and the bake back only through `ports`
    /// (`maquette_core::inbox::send_ports()` in the app).
    pub fn new(
        secrets: Arc<dyn SecretStore>,
        options: Options,
        ports: SendPorts,
        on_event: impl Fn(ProviderEvent) + Send + Sync + 'static,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                jobs: Mutex::new(Vec::new()),
                saves: Mutex::new(()),
                sending: Mutex::new(()),
                workspace: Mutex::new(None),
                frozen: Mutex::new(HashMap::new()),
                loaded: Mutex::new(HashSet::new()),
                opened: AtomicU64::new(0),
                on_event: Box::new(on_event),
                secrets,
                options,
                ports,
                #[cfg(test)]
                before_save: Mutex::new(None),
                #[cfg(test)]
                before_queue: Mutex::new(None),
            }),
        }
    }

    pub fn secrets(&self) -> &Arc<dyn SecretStore> {
        &self.shared.secrets
    }

    pub fn options(&self) -> &Options {
        &self.shared.options
    }

    /// Loads every project's jobs and resumes the ones that were running.
    /// Jobs of a previously open workspace stop polling; their state stays
    /// saved for the next time it opens.
    pub fn open_workspace(&self, root: &Path, config: &WorkspaceConfig) {
        // Held until the loaded jobs are saved. A save under way finishes
        // first; then clear forgets the old workspace, and the new one gets
        // a new generation, so a job thread or bake of the old one finds no
        // job it may change, even one with the same id here.
        let saving = self.shared.saving();
        self.clear(&saving);
        let workspace = Workspace {
            root: root.to_path_buf(),
            config: config.clone(),
            generation: self.shared.opened.fetch_add(1, Ordering::SeqCst) + 1,
        };
        *self
            .shared
            .workspace
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(workspace.clone());
        let projects = project::list(root, &config.layout).unwrap_or_default();
        let mut touched = Vec::new();
        let mut loaded = Vec::new();
        for manifest in &projects {
            let Ok(dir) = workspace.project_dir(&manifest.id) else {
                continue;
            };
            let (saved, changed, failed) = load_project(root, &dir, &manifest.id);
            if let Some(reason) = failed {
                self.shared.freeze(&manifest.id, reason);
            }
            self.shared.mark_loaded(&manifest.id);
            if changed {
                touched.push(manifest.id.clone());
            }
            loaded.extend(saved);
        }
        let mut jobs = self.shared.jobs();
        jobs.extend(loaded.into_iter().map(Entry::new));
        for project in touched {
            persist(&self.shared, &saving, &jobs, &project);
        }
        drop(jobs);
        drop(saving);
        for manifest in &projects {
            // Sends whose model came in another way first, so the heal
            // then sees their cards with no live job.
            landed::close_outdated(&self.shared, &manifest.id, landed::Spend::Site);
            settle::heal_stuck(&self.shared, &manifest.id);
        }
        pump(&self.shared);
    }

    /// A saved config change (presets, folder names) for later sends.
    pub fn set_config(&self, config: &WorkspaceConfig) {
        if let Some(workspace) = self
            .shared
            .workspace
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_mut()
        {
            workspace.config = config.clone();
        }
    }

    /// The open workspace's root, if any.
    pub fn root(&self) -> Option<PathBuf> {
        self.shared.workspace().map(|w| w.root)
    }

    /// The open workspace's root and settings, if any.
    pub fn workspace_paths(&self) -> Option<(PathBuf, maquette_model::workspace::WorkspaceConfig)> {
        self.shared.workspace().map(|w| (w.root, w.config))
    }

    /// Stops every polling thread, keeping the saved state. For app exit
    /// and workspace switches. Waits for a save under way, and a job
    /// thread that saves afterwards finds no job and writes nothing.
    pub fn close(&self) {
        self.clear(&self.shared.saving());
    }

    /// Empties the list and forgets the workspace, both under the jobs
    /// lock, so a save or send that comes later has nowhere to write.
    fn clear(&self, _saving: &Saving<'_>) {
        let mut jobs = self.shared.jobs();
        for entry in jobs.iter() {
            entry.stop.stop();
        }
        jobs.clear();
        self.shared
            .frozen
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        self.shared
            .loaded
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        *self
            .shared
            .workspace
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
    }

    pub fn list(&self, project: Option<&str>) -> Vec<ProviderJob> {
        self.shared
            .jobs()
            .iter()
            .filter(|e| project.is_none_or(|p| e.stored.job.project == p))
            .map(|e| snapshot(&e.stored))
            .collect()
    }

    /// Loads the records of `project` the open did not hold (see
    /// `store::ensure_loaded`) and starts what that resumed.
    fn load_records(&self, project: &str) -> CoreResult<()> {
        if ensure_loaded(&self.shared, project)? {
            pump(&self.shared);
        }
        // With no workspace open the caller's own check answers; nothing saves.
        if self.shared.workspace().is_some() && !self.shared.is_loaded(project) {
            return Err(CoreError::Unavailable(format!(
                "The project file or the send records of {project} could not be read just now, \
                 so nothing was changed. Try again in a moment."
            )));
        }
        Ok(())
    }

    /// [`ProviderJobs::load_records`], then refuses while saving the jobs
    /// of `project` is paused (see `store::unwritable`).
    fn ensure_saves(&self, project: &str) -> CoreResult<()> {
        self.load_records(project)?;
        let workspace = self
            .shared
            .workspace()
            .ok_or_else(|| CoreError::Unavailable("Open a workspace first.".to_string()))?;
        ensure_writable(&self.shared, &workspace, project)
    }

    /// The job `id` of `project`.
    pub fn get(&self, project: &str, id: &str) -> Option<ProviderJob> {
        self.stored(project, id).map(|stored| snapshot(&stored))
    }

    /// [`ProviderJobs::get`], or the error that says it is not there.
    fn job(&self, project: &str, id: &str) -> CoreResult<ProviderJob> {
        self.get(project, id).ok_or_else(|| no_job(project, id))
    }

    /// The job `id` of `project` as it is saved.
    fn stored(&self, project: &str, id: &str) -> Option<Stored> {
        self.shared
            .jobs()
            .iter()
            .find(|e| e.is(project, id))
            .map(|e| e.stored.clone())
    }

    /// Every job with the id `id`, whichever project it is in: for a caller
    /// that was given an id alone and has to say which projects it names.
    pub fn with_id(&self, id: &str) -> Vec<ProviderJob> {
        self.shared
            .jobs()
            .iter()
            .filter(|e| e.stored.job.id == id)
            .map(|e| snapshot(&e.stored))
            .collect()
    }

    /// Blocks until no job is queued or running, or `timeout` passes. For
    /// tests.
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let end = std::time::Instant::now() + timeout;
        while std::time::Instant::now() < end {
            let busy = self
                .shared
                .jobs()
                .iter()
                .any(|e| matches!(e.stored.job.state, JobState::Queued | JobState::Running));
            if !busy {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }
}

fn api_key(shared: &Shared, service: ProviderId) -> CoreResult<String> {
    shared.secrets.get(service)?.ok_or_else(|| {
        CoreError::Invalid(format!(
            "Add a {} API key in Settings > 3D providers first.",
            service.label()
        ))
    })
}
