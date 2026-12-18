//! Delivering a Tripo Studio send: the GLB the agent downloaded is read,
//! unpacked from meshopt, given the clip files the agent downloaded with
//! it (see `clips`), written to the inbox under the job's name and the
//! send settled.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::clips::{StudioClip, check_clips, clips_line, merge, read_clips};
use super::steps::step_done;
use super::{
    Delivered, MAX_CLIP_FILE_BYTES, MAX_DELIVERY_BYTES, StudioError, StudioResult, check_claim,
    not_studio, settings_of, state_word,
};
use crate::error::{CoreError, CoreResult};
use crate::jobs::records::write_inbox;
use crate::jobs::{
    JobKey, JobState, Provider, ProviderJobs, Stored, Workspace, is_glb, touch_asset, update_saved,
};
use crate::presets::PresetVariant;
use crate::studio::StudioStepKind;
use maquette_base::history::now_ms;
use maquette_model::assets::remove::TRASH_DIR;
use maquette_model::assets::{AssetKind, AssetStatus};

impl ProviderJobs {
    /// Takes the GLB the agent downloaded for the send it holds into the
    /// inbox: copied (the file is left where it is), unpacked when it is
    /// meshopt compressed so the inbox checks read its geometry, and
    /// written under the job's name, so the usual checks run. A character
    /// is marked as one. `clips` are the skeleton only clip files Studio
    /// keeps apart from the rigged model; they are added to it, and the
    /// answer says what became of every clip the send asked for.
    /// `credits` is the agent's figure for the whole send, when Studio
    /// gave one.
    pub fn deliver_studio(
        &self,
        project: &str,
        id: &str,
        claim: &str,
        file: &Path,
        clips: &[StudioClip],
        credits: Option<f64>,
    ) -> StudioResult<Delivered> {
        if credits.is_some_and(|c| !c.is_finite() || c < 0.0) {
            return Err(CoreError::Invalid("credits cannot be negative.".to_string()).into());
        }
        let workspace = self
            .shared
            .workspace()
            .ok_or_else(|| CoreError::Unavailable("Open a workspace first.".to_string()))?;
        self.saves_ready(project)?;
        let stored = self
            .stored(project, id)
            .ok_or_else(|| crate::jobs::no_job(project, id))?;
        Self::check_delivery(&stored, claim)?;
        let settings = settings_of(&stored.job);
        let motions = check_clips(&settings, clips)?;
        let bytes = read_glb(&workspace, file, MAX_DELIVERY_BYTES, "a delivery")?;
        let files = read_clips(&workspace, clips, |workspace, path| {
            read_glb_within(workspace, path, MAX_CLIP_FILE_BYTES)
        })?;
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
        let steps = stored
            .chain
            .studio
            .as_ref()
            .map(|s| s.steps.as_slice())
            .unwrap_or_default();
        let (bytes, outcomes) = merge(bytes, &motions, &files, &settings, steps);
        let name = write_inbox(&workspace, &stored.job.id, &bytes)?;
        if stored.job.variant == PresetVariant::Character {
            let _ = self.shared.ports.inbox.set_kind(
                &workspace.root,
                &workspace.config,
                &name,
                AssetKind::Character,
            );
        }
        let mut message = "In the Inbox, ready for its checks".to_string();
        message.push_str(&clips_line(&outcomes));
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
        let changed = update_saved(&self.shared, &key, |stored| {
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
            clips: outcomes,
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

/// Reads at most `limit` bytes of `reader`; `None` when there is more, so
/// a file that grows while it is read cannot pass the limit.
fn read_bounded(reader: impl Read, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= limit).then_some(bytes))
}

/// The folders of the workspace that Maquette keeps its own files in, as
/// paths with every link resolved: a delivery is a file the agent
/// downloaded, never one of these. When the workspace root cannot be
/// resolved nothing can be compared, so the delivery is refused rather
/// than let through.
fn own_folders(workspace: &Workspace) -> CoreResult<Vec<PathBuf>> {
    let root = fs::canonicalize(&workspace.root).map_err(|err| {
        CoreError::Invalid(format!(
            "The workspace folder {} cannot be resolved ({err}), so the delivery cannot be \
             checked against it. Nothing was taken.",
            workspace.root.display()
        ))
    })?;
    let layout = &workspace.config.layout;
    Ok([
        layout.projects.as_str(),
        layout.inbox.as_str(),
        layout.cache.as_str(),
        TRASH_DIR,
    ]
    .iter()
    .map(|name| {
        let folder = root.join(name);
        // A folder that is itself a link counts as where it leads; one that
        // is not there yet stands as the root's child.
        fs::canonicalize(&folder).unwrap_or(folder)
    })
    .collect())
}

/// True when `path` is `folder` or inside it. Compared without regard to
/// case where the file system folds it (macOS and Windows), so a path
/// spelled `INBOX` does not slip past `inbox`.
fn is_inside(path: &Path, folder: &Path) -> bool {
    if cfg!(any(target_os = "macos", target_os = "windows")) {
        let fold = |p: &Path| -> Vec<String> {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
                .collect()
        };
        let (path, folder) = (fold(path), fold(folder));
        path.len() >= folder.len() && path[..folder.len()] == folder[..]
    } else {
        path.starts_with(folder)
    }
}

/// A limit in words: `1 GB`, `64 MB`.
fn size_word(bytes: u64) -> String {
    let mb = bytes >> 20;
    if mb >= 1024 && mb.is_multiple_of(1024) {
        format!("{} GB", mb >> 10)
    } else {
        format!("{mb} MB")
    }
}

/// Reads the GLB an agent delivers: a local `.glb` file, nothing else. Not
/// a link (it could point anywhere), not inside Maquette's own folders of
/// the workspace, and read through `limit` bytes (`what` names the file's
/// kind in the refusal).
pub(super) fn read_glb(
    workspace: &Workspace,
    file: &Path,
    limit: u64,
    what: &str,
) -> CoreResult<Vec<u8>> {
    read_glb_within(workspace, file, limit)?.ok_or_else(|| {
        CoreError::Invalid(format!(
            "{} is over {}, more than {what} takes.",
            file.display(),
            size_word(limit)
        ))
    })
}

/// [`read_glb`] that answers `None` for a file over `limit` bytes instead of
/// refusing it, so a caller can refuse just that file. Every other problem
/// with the file is still an error.
pub(super) fn read_glb_within(
    workspace: &Workspace,
    file: &Path,
    limit: u64,
) -> CoreResult<Option<Vec<u8>>> {
    let is_glb_name = file
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("glb"));
    if !is_glb_name {
        return Err(CoreError::Invalid(format!(
            "{} is not a .glb file. Download the GLB to a local file and pass its path.",
            file.display()
        )));
    }
    let meta = fs::symlink_metadata(file).map_err(|e| CoreError::io(file, e))?;
    if meta.file_type().is_symlink() {
        return Err(CoreError::Invalid(format!(
            "{} is a link, not the downloaded file. Pass the .glb itself.",
            file.display()
        )));
    }
    if !meta.is_file() {
        return Err(CoreError::Invalid(format!(
            "{} is not a file.",
            file.display()
        )));
    }
    let resolved = fs::canonicalize(file).map_err(|e| CoreError::io(file, e))?;
    if own_folders(workspace)?
        .iter()
        .any(|folder| is_inside(&resolved, folder))
    {
        return Err(CoreError::Invalid(format!(
            "{} is inside the workspace's own folders. Download the model to another folder (the Downloads folder will do) and pass that path.",
            file.display()
        )));
    }
    if meta.len() > limit {
        return Ok(None);
    }
    let handle = fs::File::open(file).map_err(|e| CoreError::io(file, e))?;
    // The file just opened is the one that was checked.
    if !handle.metadata().is_ok_and(|m| m.is_file()) {
        return Err(CoreError::Invalid(format!(
            "{} is not a file.",
            file.display()
        )));
    }
    let Some(bytes) = read_bounded(handle, limit).map_err(|e| CoreError::io(file, e))? else {
        return Ok(None);
    };
    if !is_glb(&bytes) {
        return Err(CoreError::Invalid(format!(
            "{} is not a GLB (it does not start with glTF). Download it again.",
            file.display()
        )));
    }
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{is_inside, read_bounded, read_glb};
    use crate::jobs::Workspace;
    use std::path::Path;

    #[test]
    fn a_reader_that_passes_the_limit_is_refused() {
        assert_eq!(
            read_bounded(Cursor::new(vec![1u8; 10]), 10).expect("read"),
            Some(vec![1u8; 10])
        );
        assert_eq!(
            read_bounded(Cursor::new(vec![1u8; 11]), 10).expect("read"),
            None
        );
        // An endless reader still stops.
        assert_eq!(read_bounded(std::io::repeat(7), 64).expect("read"), None);
    }

    #[test]
    fn a_path_in_a_folder_is_told_by_whole_parts() {
        let folder = Path::new("/ws/inbox");
        assert!(is_inside(Path::new("/ws/inbox/a.glb"), folder));
        assert!(is_inside(Path::new("/ws/inbox"), folder));
        assert!(!is_inside(Path::new("/ws/inbox-old/a.glb"), folder));
        assert!(!is_inside(Path::new("/ws/other/a.glb"), folder));
        // Where the file system folds case, another spelling is the same folder.
        let folds = cfg!(any(target_os = "macos", target_os = "windows"));
        assert_eq!(is_inside(Path::new("/ws/INBOX/a.glb"), folder), folds);
    }

    #[test]
    fn a_delivery_is_refused_when_the_workspace_root_cannot_be_resolved() {
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("download.glb");
        std::fs::write(&file, maquette_glb::fixture::clean_prop()).expect("glb");
        let workspace = Workspace {
            root: dir.path().join("no-such-workspace"),
            config: Default::default(),
            generation: 1,
        };
        let message = read_glb(&workspace, &file, 1 << 20, "a delivery")
            .expect_err("refused")
            .to_string();
        assert!(message.contains("cannot be resolved"), "{message}");
        // The same file passes where the root is there.
        let here = Workspace {
            root: dir.path().to_path_buf(),
            ..workspace
        };
        read_glb(&here, &file, 1 << 20, "a delivery").expect("a file beside the folders");
        // The same file is too much for a smaller limit.
        let size = std::fs::metadata(&file).expect("meta").len();
        let message = read_glb(&here, &file, size - 1, "a clip file")
            .expect_err("over the limit")
            .to_string();
        assert!(message.contains("more than a clip file takes"), "{message}");
    }
}
