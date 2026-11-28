//! Sending: checking a request and resolving its settings, starting one
//! send or a batch, and releasing a send that waits for approval.

use std::fs;
use std::path::{Path, PathBuf};

use super::ids::next_id;
use super::{
    BatchFailure, BatchRequest, BatchSent, CancelMode, Entry, JobKey, JobState, MAX_BATCH,
    MAX_IMAGES, Provider, ProviderEvent, ProviderJob, ProviderJobs, SendRequest, Shared, Stored,
    Workspace, api_key, persist, pump, snapshot, touch_asset, update,
};
use crate::error::{CoreError, CoreResult};
use crate::handoff::Handoff;
use crate::meshy;
use crate::presets::{ProviderId, meshy_problem, tripo_problem};
use crate::studio::{TripoStudioSettings, studio_problem};

/// What a Tripo Studio send says while no agent has claimed it.
pub(super) const AGENT_WAIT: &str = "Waiting for an agent with the Tripo Studio MCP to claim it";
use maquette_base::history::now_ms;
use maquette_model::assets::{self, AssetStatus, Stage};
use maquette_model::project;
use maquette_model::workspace::is_single_segment;

impl ProviderJobs {
    /// Checks a send and resolves its settings, without starting anything.
    pub fn prepare(&self, request: &SendRequest) -> CoreResult<ProviderJob> {
        let workspace = self
            .shared
            .workspace()
            .ok_or_else(|| CoreError::Unavailable("Open a workspace first.".to_string()))?;
        prepare(&self.shared, &workspace, request)
    }

    /// Starts a send. With `approval`, an API job waits in Approval until
    /// [`ProviderJobs::approve`]; By hand never waits.
    pub fn send(
        &self,
        request: &SendRequest,
        approval: bool,
        via_agent: bool,
    ) -> CoreResult<ProviderJob> {
        let _one = self.shared.sending();
        self.send_in(request, approval, via_agent, None)
    }

    /// Sends several assets to one provider, one model each, on the batch
    /// settings or an item's own. Every item is checked before any goes out, so a bad one stops
    /// the batch while nothing is spent. With `approval`, the API jobs all
    /// wait in Approval for one decision.
    pub fn send_batch(
        &self,
        request: &BatchRequest,
        approval: bool,
        via_agent: bool,
    ) -> CoreResult<BatchSent> {
        let workspace = self
            .shared
            .workspace()
            .ok_or_else(|| CoreError::Unavailable("Open a workspace first.".to_string()))?;
        if request.items.is_empty() {
            return Err(CoreError::Invalid(
                "Choose at least one asset to send.".to_string(),
            ));
        }
        if request.items.len() > MAX_BATCH {
            return Err(CoreError::Invalid(format!(
                "Send at most {MAX_BATCH} assets in one batch."
            )));
        }
        for (n, item) in request.items.iter().enumerate() {
            if request.items[..n].iter().any(|i| i.asset == item.asset) {
                return Err(CoreError::Invalid(format!(
                    "{} is in the batch twice.",
                    item.asset
                )));
            }
        }
        for item in &request.items {
            prepare(&self.shared, &workspace, &request.send_request(item)).map_err(|err| {
                let name =
                    project::load(&workspace.root, &workspace.config.layout, &request.project)
                        .ok()
                        .and_then(|m| assets::find(&m, &item.asset).ok().map(|a| a.name.clone()))
                        .unwrap_or_else(|| item.asset.clone());
                CoreError::Invalid(format!("{name}: {err}"))
            })?;
        }
        let _one = self.shared.sending();
        let batch = {
            let jobs = self.shared.jobs();
            let stamp = now_ms() as u64;
            (0u32..)
                .map(|n| {
                    if n == 0 {
                        format!("batch-{stamp:x}")
                    } else {
                        format!("batch-{stamp:x}-{n}")
                    }
                })
                .find(|id| {
                    !jobs
                        .iter()
                        .any(|e| e.stored.job.batch.as_deref() == Some(id))
                })
                .unwrap_or_else(|| format!("batch-{stamp:x}"))
        };
        let mut sent = BatchSent {
            batch: batch.clone(),
            jobs: Vec::new(),
            failed: Vec::new(),
        };
        for item in &request.items {
            match self.send_in(
                &request.send_request(item),
                approval,
                via_agent,
                Some(&batch),
            ) {
                Ok(job) => sent.jobs.push(job),
                Err(err) => sent.failed.push(BatchFailure {
                    asset: item.asset.clone(),
                    message: err.to_string(),
                }),
            }
        }
        Ok(sent)
    }

    /// Every job of a batch, in the order it was sent.
    pub fn batch(&self, batch: &str) -> Vec<ProviderJob> {
        self.shared
            .jobs()
            .iter()
            .filter(|e| e.stored.job.batch.as_deref() == Some(batch))
            .map(|e| snapshot(&e.stored))
            .collect()
    }

    /// Checks and queues one send. The caller holds `sending`, so the
    /// checks still hold when the job goes in.
    fn send_in(
        &self,
        request: &SendRequest,
        approval: bool,
        via_agent: bool,
        batch: Option<&str>,
    ) -> CoreResult<ProviderJob> {
        let workspace = self
            .shared
            .workspace()
            .ok_or_else(|| CoreError::Unavailable("Open a workspace first.".to_string()))?;
        let mut job = prepare(&self.shared, &workspace, request)?;
        job.via_agent = via_agent;
        job.batch = batch.map(str::to_string);
        let project_dir = workspace.project_dir(&job.project)?;
        let status = if job.provider == Provider::ByHand {
            let images: Vec<PathBuf> = job.images.iter().map(|i| project_dir.join(i)).collect();
            let (dir, card) = Handoff {
                id: &job.id,
                project: &job.project,
                asset: &job.asset,
                asset_name: &job.asset_name,
                service: job.service,
                variant: job.variant,
                images: &images,
                views: &job.views,
                tripo: job.tripo.as_ref(),
                meshy: job.meshy.as_ref(),
                studio: job.studio,
                prompt: job.prompt.as_deref(),
            }
            .write(&project_dir)?;
            job.handoff = Some(dir.display().to_string());
            job.card = Some(card);
            job.state = JobState::Waiting;
            job.message = Some("Waiting for your model".to_string());
            AssetStatus::Queued
        } else if approval {
            job.state = JobState::Approval;
            job.message = Some("Waiting for your approval before spending credits".to_string());
            AssetStatus::Queued
        } else if job.provider == Provider::TripoStudio {
            job.state = JobState::WaitingForAgent;
            job.message = Some(AGENT_WAIT.to_string());
            AssetStatus::Queued
        } else {
            job.state = JobState::Queued;
            AssetStatus::Queued
        };
        let stored = Stored::new(job.clone());
        #[cfg(test)]
        self.shared.run_before_queue();
        let saving = self.shared.saving();
        self.shared
            .still_open(&saving, Some(workspace.generation))?;
        let mut jobs = self.shared.jobs();
        jobs.push(Entry::new(stored.clone()));
        persist(&self.shared, &saving, &jobs, &job.project);
        drop(jobs);
        drop(saving);
        if job.provider == Provider::ByHand {
            super::spend::record_by_hand(&self.shared, &stored);
        }
        touch_asset(
            &self.shared,
            &job.project,
            &job.asset,
            Some(Stage::Tripo),
            status,
        );
        self.shared.emit(ProviderEvent::Job {
            job: Box::new(snapshot(&stored)),
        });
        pump(&self.shared);
        Ok(self.get(&job.project, &job.id).unwrap_or(job))
    }

    /// Releases the job `id` of `project`, which waits for approval.
    pub fn approve(&self, project: &str, id: &str) -> CoreResult<ProviderJob> {
        update(&self.shared, &JobKey::new(project, id), true, |stored| {
            if stored.job.state != JobState::Approval {
                return Err(CoreError::Invalid(
                    "This send is not waiting for approval.".to_string(),
                ));
            }
            if stored.job.provider == Provider::TripoStudio {
                stored.job.state = JobState::WaitingForAgent;
                stored.job.message = Some(AGENT_WAIT.to_string());
            } else {
                stored.job.state = JobState::Queued;
                stored.job.message = None;
            }
            Ok(())
        })?;
        pump(&self.shared);
        self.job(project, id)
    }
}

fn check_image(project_dir: &Path, rel: &str) -> CoreResult<PathBuf> {
    let clean = rel.replace('\\', "/");
    let ok = !clean.starts_with('/')
        && !clean.contains(':')
        && clean
            .split('/')
            .all(|part| is_single_segment(part) || part.is_empty());
    if !ok || clean.split('/').any(|p| p.is_empty()) {
        return Err(CoreError::Invalid(format!(
            "{rel} is not an image in this project."
        )));
    }
    let path = project_dir.join(&clean);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !["png", "jpg", "jpeg", "webp"].contains(&ext.as_str()) {
        return Err(CoreError::Invalid(format!(
            "{rel} is not a PNG, JPEG or WebP image."
        )));
    }
    let meta = fs::metadata(&path).map_err(|e| CoreError::io(&path, e))?;
    if meta.len() > meshy::MAX_IMAGE_BYTES {
        return Err(CoreError::Invalid(format!(
            "{rel} is over 20 MB, the most Tripo and Meshy take."
        )));
    }
    Ok(path)
}

fn prepare(
    shared: &Shared,
    workspace: &Workspace,
    request: &SendRequest,
) -> CoreResult<ProviderJob> {
    let manifest = project::load(&workspace.root, &workspace.config.layout, &request.project)?;
    let asset = assets::find(&manifest, &request.asset)?.clone();
    let project_dir = workspace.project_dir(&request.project)?;
    if request.images.is_empty() {
        return Err(CoreError::Invalid(
            "Pick at least one image to send.".to_string(),
        ));
    }
    if request.images.len() > MAX_IMAGES {
        return Err(CoreError::Invalid(format!(
            "Send at most {MAX_IMAGES} images: front, left, back and right."
        )));
    }
    for image in &request.images {
        check_image(&project_dir, image)?;
    }
    let (images, views) = maquette_model::refs::send_order(&asset, &request.images);
    let service = request
        .provider
        .settings_service()
        .unwrap_or(request.service);
    let studio_send = request.provider == Provider::TripoStudio;
    let providers = &workspace.config.providers;
    let (tripo, meshy) = match service {
        ProviderId::Tripo => {
            let preset = request
                .tripo
                .clone()
                .unwrap_or_else(|| providers.tripo(request.variant).clone());
            // A Tripo Studio send is checked on its Studio settings below.
            if let Some(problem) = tripo_problem(&preset).filter(|_| !studio_send) {
                return Err(CoreError::Invalid(problem));
            }
            (Some(preset), None)
        }
        ProviderId::Meshy => {
            let preset = request
                .meshy
                .clone()
                .unwrap_or_else(|| providers.meshy(request.variant).clone());
            if let Some(problem) = meshy_problem(&preset) {
                return Err(CoreError::Invalid(problem));
            }
            (None, Some(preset))
        }
    };
    let prompt = check_prompt(service, request.prompt.as_deref())?;
    let studio = tripo
        .as_ref()
        .filter(|_| request.provider == Provider::ByHand)
        .map(|preset| {
            request
                .studio
                .unwrap_or_default()
                .resolve(preset, request.variant)
        });
    let tripo_studio = match (&tripo, studio_send) {
        (Some(preset), true) => {
            let settings = request
                .tripo_studio
                .clone()
                .unwrap_or_else(|| TripoStudioSettings::from_preset(preset, request.variant));
            if let Some(problem) = studio_problem(&settings) {
                return Err(CoreError::Invalid(problem));
            }
            Some(settings)
        }
        _ => None,
    };
    if let Some(service) = request.provider.service() {
        api_key(shared, service)?;
    }
    let jobs = shared.jobs();
    if let Some(earlier) = &request.redo_of
        && !jobs.iter().any(|e| {
            e.stored.job.id == *earlier
                && e.stored.job.project == request.project
                && e.stored.job.asset == request.asset
        })
    {
        return Err(CoreError::Invalid(format!(
            "There is no send {earlier} of {} to redo.",
            asset.name
        )));
    }
    if let Some(busy) = jobs.iter().find(|e| {
        e.stored.job.project == request.project
            && e.stored.job.asset == request.asset
            && e.stored.job.provider == request.provider
            && matches!(
                e.stored.job.state,
                JobState::Approval
                    | JobState::Queued
                    | JobState::Running
                    | JobState::WaitingForAgent
            )
    }) {
        return Err(CoreError::Invalid(format!(
            "{} is already on its way to {} ({}).",
            asset.name,
            request.provider.label(),
            busy.stored.job.id
        )));
    }
    let id = next_id(
        jobs.iter().map(|e| &e.stored.job),
        &request.project,
        &project_dir,
        &asset.id,
    );
    let estimate = match &tripo_studio {
        Some(settings) => Some(settings.credits()),
        None => crate::pricing::estimate(
            request.provider,
            request.variant,
            tripo.as_ref(),
            meshy.as_ref(),
        ),
    };
    Ok(ProviderJob {
        id,
        project: request.project.clone(),
        asset: asset.id.clone(),
        asset_name: asset.name.clone(),
        provider: request.provider,
        service,
        variant: request.variant,
        images,
        views,
        tripo,
        meshy,
        state: JobState::Queued,
        phase: None,
        progress: 0.0,
        remote_id: None,
        credits: None,
        created_at_ms: now_ms(),
        started_at_ms: None,
        finished_at_ms: None,
        message: None,
        inbox_file: None,
        handoff: None,
        card: None,
        version: None,
        via_agent: false,
        cancel: CancelMode::Free,
        batch: None,
        prompt,
        redo_of: request.redo_of.clone(),
        estimate,
        split: None,
        studio,
        retexture: None,
        denied: false,
        tripo_studio,
        agent: None,
    })
}

/// The most characters Meshy takes in a texture prompt.
const MAX_PROMPT: usize = 800;

/// A trimmed prompt, `None` when blank. Only Meshy takes one.
fn check_prompt(service: ProviderId, prompt: Option<&str>) -> CoreResult<Option<String>> {
    let Some(text) = prompt.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    if service != ProviderId::Meshy {
        return Err(CoreError::Invalid(
            "Only Meshy takes a texture prompt; Tripo makes the model from the images alone."
                .to_string(),
        ));
    }
    if text.chars().count() > MAX_PROMPT {
        return Err(CoreError::Invalid(format!(
            "Keep the texture prompt to {MAX_PROMPT} characters; Meshy refuses longer ones."
        )));
    }
    Ok(Some(text.to_string()))
}
