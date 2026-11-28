//! Delivering a Tripo Studio send: the GLB the agent downloaded is read,
//! unpacked from meshopt, written to the inbox under the job's name and
//! the send settled.

use std::fs;
use std::path::Path;

use super::steps::step_done;
use super::{
    Delivered, MAX_DELIVERY_BYTES, StudioError, StudioResult, check_claim, not_studio, settings_of,
    state_word,
};
use crate::error::{CoreError, CoreResult};
use crate::jobs::records::write_inbox;
use crate::jobs::{JobKey, JobState, Provider, ProviderJobs, Stored, is_glb, touch_asset, update};
use crate::presets::PresetVariant;
use crate::studio::settings::motion_name;
use crate::studio::{StudioStepKind, StudioTaskStatus};
use maquette_base::history::now_ms;
use maquette_model::assets::{AssetKind, AssetStatus};

impl ProviderJobs {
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
            .ok_or_else(|| crate::jobs::no_job(project, id))?;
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
            crate::jobs::settle::settle_asset(&self.shared, project, &stored.job.asset);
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
