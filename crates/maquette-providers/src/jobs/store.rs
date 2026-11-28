//! Saving and loading `providers.json`, changing one job, and moving its
//! asset on the Board.

use std::fs;
use std::io;
use std::path::Path;

use super::{
    CLOSED_WHILE_SENDING, Entry, FILE_VERSION, JOBS_FILE, JobKey, JobState, JobsFile,
    KEEP_FINISHED, Provider, ProviderEvent, Saving, Shared, Stored, Workspace, snapshot,
};
use super::{ids, landed, settle, spend, split_bake};
use crate::error::{CoreError, CoreResult};
use crate::json::write_json;
use maquette_base::history::now_ms;
use maquette_model::assets::{self, AssetStatus, Stage};
use maquette_model::project::{self, ProjectManifest};

/// What a Tripo Studio send an agent held says after a restart.
pub(super) const STUDIO_RESUMED: &str = "Maquette restarted while an agent held this send. It \
     waits for an agent to claim it again; the Studio tasks already reported are kept, so \
     nothing is paid twice.";

/// Fixes a saved job up for a fresh start. True when it changed.
pub(super) fn resume_fixup(stored: &mut Stored) -> bool {
    let job = &mut stored.job;
    match job.state {
        JobState::Approval => {
            job.state = JobState::Failed;
            job.message = Some(
                "Maquette closed before you approved this send. Nothing was spent.".to_string(),
            );
            job.finished_at_ms = Some(now_ms());
            true
        }
        JobState::Running if job.provider == Provider::TripoStudio => {
            // The agent's claim ends with this app: any agent may claim it
            // again, and gets the same keys and the tasks already reported.
            job.state = JobState::WaitingForAgent;
            job.phase = None;
            job.message = Some(STUDIO_RESUMED.to_string());
            if let Some(studio) = stored.chain.studio.as_mut() {
                studio.claim = None;
            }
            true
        }
        JobState::Running if stored.chain.sending && stored.chain.model_task.is_none() => {
            job.state = JobState::Failed;
            job.message = Some(CLOSED_WHILE_SENDING.to_string());
            job.finished_at_ms = Some(now_ms());
            true
        }
        JobState::Running => {
            // Queued again; the chain says where to pick up.
            job.state = JobState::Queued;
            job.message = Some(if stored.chain.model_task.is_some() {
                "Picking up where it left off".to_string()
            } else {
                "Starting again".to_string()
            });
            true
        }
        _ => false,
    }
}

/// A project's saved jobs, with each By hand folder as a path on this
/// computer.
/// True as well when a folder was saved the older way, as an absolute
/// path, so the file is written again in the new form.
/// The third part is why the file could not be loaded (see [`check`]), in
/// which case the jobs are none and the caller keeps the project read only.
pub(super) fn load(root: &Path, project_dir: &Path) -> (Vec<Stored>, bool, Option<String>) {
    let (mut jobs, failed) = match check(project_dir) {
        Ok(jobs) => (jobs, None),
        Err(reason) => (Vec::new(), Some(reason)),
    };
    let mut older = false;
    for stored in &mut jobs {
        let job = &mut stored.job;
        if let Some(recorded) = job.handoff.take() {
            older |= crate::fs::looks_absolute(&recorded);
            job.handoff = Some(handoff_here(root, project_dir, &job.id, &recorded));
        }
    }
    (jobs, older, failed)
}

/// [`load`] and the fix-ups every loaded job gets, for the open and for a
/// project loaded on first touch (see [`ensure_loaded`]). True when a job
/// changed and the file wants writing.
pub(super) fn load_project(
    root: &Path,
    project_dir: &Path,
    project: &str,
) -> (Vec<Stored>, bool, Option<String>) {
    let (mut saved, mut changed, failed) = load(root, project_dir);
    for stored in &mut saved {
        // A job belongs to the project whose folder holds it, also in a
        // project folder copied by hand.
        let moved = stored.job.project != project;
        stored.job.project = project.to_string();
        let baking = split_bake::resume(stored);
        changed |= resume_fixup(stored) || moved || baking;
    }
    // Ids are kept as they were saved, whichever numbering made them:
    // another project may hold the same one. Only inside one project must
    // each be a job of its own.
    changed |= ids::make_unique(&mut saved, &ids::handoff_names(project_dir));
    (saved, changed, failed)
}

/// Reads the records of `project` into the job list when the open did not:
/// a project whose manifest could not be read then, or whose folder arrived
/// (by sync, say) while the workspace was open. Without them in the list the
/// next save would write the new job alone over `providers.json` and lose
/// every record in it. The records get the same checks and fix-ups as at
/// open, under the saving lock; when the file cannot be loaded the project
/// is frozen like one that failed at open. A project whose manifest still
/// cannot be read is left alone, and [`persist`] writes nothing for it.
/// True when records were loaded. Call before taking the saving lock.
pub(super) fn ensure_loaded(shared: &Shared, project: &str) -> CoreResult<bool> {
    if shared.is_loaded(project) {
        return Ok(false);
    }
    let Some(workspace) = shared.workspace() else {
        return Ok(false);
    };
    let dir = workspace.project_dir(project)?;
    if project::load(&workspace.root, &workspace.config.layout, project).is_err() {
        return Ok(false);
    }
    let saving = shared.saving();
    let mut jobs = shared.jobs();
    // The workspace may have been closed or switched while this waited.
    if shared.generation() != Some(workspace.generation) || !shared.mark_loaded(project) {
        return Ok(false);
    }
    let (saved, changed, failed) = load_project(&workspace.root, &dir, project);
    if let Some(reason) = failed {
        shared.freeze(project, reason);
    }
    jobs.extend(saved.into_iter().map(Entry::new));
    if changed {
        persist(shared, &saving, &jobs, project);
    }
    drop(jobs);
    drop(saving);
    landed::close_outdated(shared, project, landed::Spend::Site);
    settle::heal_stuck(shared, project);
    Ok(true)
}

/// True when `project` is a project of the open workspace (its folder is
/// there) whose records are still not in the job list, so nothing may
/// change for it yet. A project with no folder has no records to lose: the
/// caller's own lookup answers for it.
pub(super) fn not_loaded(shared: &Shared, project: &str) -> bool {
    if shared.is_loaded(project) {
        return false;
    }
    let Some(workspace) = shared.workspace() else {
        return false;
    };
    workspace.project_dir(project).is_ok_and(|dir| dir.exists())
}

/// Where a recorded handoff folder is on this computer. Files save it
/// relative to the workspace; an older file's absolute path is used as it
/// is when it is inside this workspace or still there, and otherwise (a
/// path from another computer) the job's own folder stands in for it when
/// that is here.
fn handoff_here(root: &Path, project_dir: &Path, job: &str, recorded: &str) -> String {
    let path = crate::fs::from_workspace(root, recorded);
    if !crate::fs::looks_absolute(recorded) || path.starts_with(root) || path.is_dir() {
        return path.display().to_string();
    }
    let own = project_dir
        .join(super::super::handoff::HANDOFF_DIR)
        .join(job);
    if own.is_dir() { own } else { path }.display().to_string()
}

/// Reads a project's `providers.json`: its jobs, or why this Maquette
/// cannot (it cannot be read, is damaged, is from a newer Maquette, or holds
/// a record this one does not know, such as a send kind it lacks). A missing
/// or empty file holds no jobs.
///
/// A file this Maquette cannot read must not be written over: it would
/// replace the task ids in it, which are credits already spent. And a job
/// list loaded from it is empty, so even after the file reads again a save
/// from that list would wipe its records: see [`Shared::frozen`].
fn check(project_dir: &Path) -> Result<Vec<Stored>, String> {
    let path = project_dir.join(JOBS_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(format!("it cannot be read ({err})")),
    };
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    match serde_json::from_str::<JobsFile>(&text) {
        Ok(file) if file.version <= FILE_VERSION => Ok(file.jobs),
        Ok(file) => Err(format!(
            "it is from a newer Maquette (file version {})",
            file.version
        )),
        Err(err) => Err(format!("this Maquette cannot read it ({err})")),
    }
}

/// Why `providers.json` of `project` must not be written over right now, or
/// `None` when it can be. Two cases: its records were not loaded when the
/// workspace opened (kept until the next open, even if the file reads fine
/// by then, because the job list holds none of them), or the file stopped
/// being one this Maquette reads while the workspace was open (saves resume
/// by themselves once it reads again, since the list holds its records).
pub(super) fn unwritable(shared: &Shared, project: &str, project_dir: &Path) -> Option<String> {
    if let Some(reason) = shared.frozen_reason(project) {
        return Some(format!(
            "its records could not be loaded ({reason}) and have to be loaded again, which a reopen \
             does"
        ));
    }
    check(project_dir).err()
}

/// Refuses a change to the jobs of `project` while saving them is paused
/// (see [`unwritable`]). Every call an agent makes about a send passes
/// here too, so the agent stops and tells the person instead of working
/// on records that would never reach the disk.
pub(super) fn ensure_writable(
    shared: &Shared,
    workspace: &Workspace,
    project: &str,
) -> CoreResult<()> {
    let dir = workspace.project_dir(project)?;
    ensure_loaded(shared, project)?;
    if not_loaded(shared, project) {
        tracing::warn!(project, "the project's records are not loaded yet");
        return Err(CoreError::Unavailable(format!(
            "The project file or the send records of {project} ({JOBS_FILE}) could not be read \
             just now, so nothing can be sent or recorded for it yet. Try again in a moment; if \
             it keeps failing, stop and tell the person."
        )));
    }
    match unwritable(shared, project, &dir) {
        Some(reason) => {
            tracing::warn!(project, reason, "saving the provider jobs is paused");
            Err(CoreError::Unavailable(format!(
                "Saving the send records of {project} ({JOBS_FILE}) is paused and they are kept \
                 as they are: {reason}. Stop and tell the person to update Maquette, or restore \
                 the file from the sync history, then reopen the workspace. Nothing can be sent \
                 or recorded for this project until then."
            )))
        }
        None => Ok(()),
    }
}

/// Writes a project's jobs from `jobs`, the list as the caller changed it.
/// Keeps the newest finished ones only.
///
/// The caller holds `saving` from its change to the list until here, so
/// close cannot clear the list in between. It also holds the jobs lock
/// from its change through this write, so nobody reads a job's new state
/// (a send seen as finished, say) before it is on disk: another open of
/// the workspace, or the next start, would otherwise load the old state.
///
/// True when the file was written; false when saving is paused or the
/// workspace has closed (see [`unwritable`]) or the write failed.
pub(super) fn persist(
    shared: &Shared,
    _saving: &Saving<'_>,
    jobs: &[Entry],
    project: &str,
) -> bool {
    #[cfg(test)]
    {
        let hook = shared
            .before_save
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(hook) = hook {
            hook();
        }
    }
    let Some(workspace) = shared.workspace() else {
        return false;
    };
    let Ok(dir) = workspace.project_dir(project) else {
        return false;
    };
    if !shared.is_loaded(project) {
        tracing::warn!(
            project,
            "not saving the provider jobs: the records on disk were not loaded yet"
        );
        return false;
    }
    if let Some(reason) = unwritable(shared, project, &dir) {
        tracing::warn!(
            project,
            reason,
            "not saving the provider jobs: the file is not ours to replace"
        );
        return false;
    }
    let mine: Vec<Stored> = jobs
        .iter()
        .filter(|e| e.stored.job.project == project)
        .map(|e| e.stored.clone())
        .collect();
    write_project(&workspace.root, &dir, mine)
}

fn write_project(root: &Path, dir: &Path, mut mine: Vec<Stored>) -> bool {
    // Saved relative to the workspace, so the file reads on every computer.
    for stored in &mut mine {
        if let Some(folder) = stored.job.handoff.as_deref() {
            stored.job.handoff = Some(crate::fs::to_workspace(root, Path::new(folder)));
        }
    }
    let finished = mine.iter().filter(|s| !s.job.state.is_active()).count();
    if finished > KEEP_FINISHED {
        let mut drop = finished - KEEP_FINISHED;
        mine.retain(|s| {
            if drop > 0 && !s.job.state.is_active() && s.job.state != JobState::Inbox {
                drop -= 1;
                false
            } else {
                true
            }
        });
    }
    let file = JobsFile {
        version: FILE_VERSION,
        jobs: mine,
    };
    match write_json(&dir.join(JOBS_FILE), &file) {
        Ok(()) => true,
        Err(err) => {
            tracing::warn!(error = %err, "could not save the provider jobs");
            false
        }
    }
}

/// Changes the job `key` names, saves it when `save` and tells the UI.
pub(super) fn update(
    shared: &Shared,
    key: &JobKey,
    save: bool,
    change: impl FnOnce(&mut Stored) -> CoreResult<()>,
) -> CoreResult<()> {
    update_with(shared, key, save, true, change)
}

/// [`update`], writing the credits ledger line the change calls for only
/// when `spend`.
pub(super) fn update_with(
    shared: &Shared,
    key: &JobKey,
    save: bool,
    spend: bool,
    change: impl FnOnce(&mut Stored) -> CoreResult<()>,
) -> CoreResult<()> {
    change_job(shared, None, key, (save, spend), change).map(|_| ())
}

/// [`update`] for an agent's call: the change is made in memory as ever,
/// but a save that did not reach the disk (saving paused, or the write
/// failed) is an error, so the agent is not told it went through. The
/// change stays in the list and is written by the next save once saving
/// resumes.
pub(super) fn update_saved(
    shared: &Shared,
    key: &JobKey,
    change: impl FnOnce(&mut Stored) -> CoreResult<()>,
) -> CoreResult<()> {
    if change_job(shared, None, key, (true, true), change)? {
        return Ok(());
    }
    Err(not_saved(shared, &key.project))
}

/// The error for a change that was made but not written.
fn not_saved(shared: &Shared, project: &str) -> CoreError {
    let Some(workspace) = shared.workspace() else {
        return CoreError::Unavailable("The workspace has closed.".to_string());
    };
    match ensure_writable(shared, &workspace, project) {
        Err(err) => err,
        Ok(()) => CoreError::Unavailable(format!(
            "The send records of {project} ({JOBS_FILE}) could not be written, so this change \
             is not saved yet. Stop and tell the person."
        )),
    }
}

/// [`update`] for a job thread or bake started under workspace
/// `generation`: refused once that workspace has closed, so it never
/// changes a job of the next one that has the same project and id.
pub(super) fn update_in(
    shared: &Shared,
    generation: u64,
    key: &JobKey,
    save: bool,
    change: impl FnOnce(&mut Stored) -> CoreResult<()>,
) -> CoreResult<()> {
    change_job(shared, Some(generation), key, (save, true), change).map(|_| ())
}

/// How a job that is not there reads.
pub(super) fn no_job(project: &str, id: &str) -> CoreError {
    CoreError::NotFound(format!("the job {id} in {project}"))
}

fn change_job(
    shared: &Shared,
    generation: Option<u64>,
    key: &JobKey,
    (save, spend): (bool, bool),
    change: impl FnOnce(&mut Stored) -> CoreResult<()>,
) -> CoreResult<bool> {
    if save && generation.is_none() {
        ensure_loaded(shared, &key.project)?;
    }
    // A change that is not saved (progress) need not wait for a write.
    let saving = save.then(|| shared.saving());
    let (job, before, after, saved) = {
        let mut jobs = shared.jobs();
        // Checked under the jobs lock, which close holds to empty the list
        // and forget the workspace, so the list is still this generation's.
        if generation.is_some_and(|g| shared.generation() != Some(g)) {
            return Err(CoreError::Unavailable(
                "The workspace this job ran in has closed.".to_string(),
            ));
        }
        let entry = jobs
            .iter_mut()
            .find(|e| e.is(&key.project, &key.id))
            .ok_or_else(|| no_job(&key.project, &key.id))?;
        let before = spend::before(&entry.stored);
        change(&mut entry.stored)?;
        let job = snapshot(&entry.stored);
        let after = entry.stored.clone();
        // Still under the jobs lock: the new state is on disk before
        // anyone can read it.
        let saved = saving
            .as_ref()
            .is_none_or(|saving| persist(shared, saving, &jobs, &after.job.project));
        (job, before, after, saved)
    };
    drop(saving);
    shared.emit(ProviderEvent::Job { job: Box::new(job) });
    if spend {
        spend::record(shared, &before, &after);
    }
    Ok(saved)
}

pub(super) fn touch_asset(
    shared: &Shared,
    project: &str,
    asset: &str,
    stage: Option<Stage>,
    status: AssetStatus,
) {
    let Some(workspace) = shared.workspace() else {
        return;
    };
    if let Some(manifest) = touch_in(&workspace, project, asset, stage, status) {
        shared.emit(ProviderEvent::Project { project: manifest });
    }
}

/// Moves an asset of `workspace` on the Board and sets its status. The
/// changed project, for the caller to tell the UI.
pub(super) fn touch_in(
    workspace: &Workspace,
    project: &str,
    asset: &str,
    stage: Option<Stage>,
    status: AssetStatus,
) -> Option<ProjectManifest> {
    let changed = project::modify(&workspace.root, &workspace.config.layout, project, |m| {
        if let Some(stage) = stage
            && assets::find(m, asset)?.stage < stage
        {
            assets::move_to(m, asset, stage)?;
        }
        assets::set_status(m, asset, status)
    });
    changed
        .inspect_err(|err| tracing::warn!(error = %err, "could not update the asset"))
        .ok()
}
