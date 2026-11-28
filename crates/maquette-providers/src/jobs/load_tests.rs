//! Tests for projects whose records the open did not load: a folder that
//! arrives while the workspace is open, a manifest that failed to read at
//! open. Their saved jobs must survive the first send, and a file that
//! cannot be loaded then freezes the project like one that failed at open.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::save_tests::{add_asset_in, lantern, saved_ids, unreadable_files, workspace_with_job};
use super::tests::meshy_job;
use super::unreadable_tests::open_jobs;
use super::{JOBS_FILE, JobKey, ProviderJobs, SendRequest, update, update_saved};
use maquette_model::project::{self, NewProject, ProjectTemplate};
use maquette_model::workspace::WorkspaceConfig;

/// A second project, `late-isle`, made after the workspace opened, with
/// the saved finished job `ember-1` in its `providers.json`. Returns its
/// folder and a request to send its asset.
fn late_project(
    root: &Path,
    config: &WorkspaceConfig,
    jobs_file: Option<&str>,
) -> (PathBuf, SendRequest) {
    let manifest = project::create(
        root,
        &config.layout,
        NewProject {
            name: "Late Isle".into(),
            template: ProjectTemplate::FloatingDiorama,
            target: Default::default(),
            game: None,
            site_repo: None,
            source_folder: None,
        },
    )
    .expect("project");
    let request = add_asset_in(root, config, &manifest.id);
    let dir = project::dir(root, &config.layout, &manifest.id).expect("dir");
    let mut stored = meshy_job("failed", json!({}));
    stored.job.id = "ember-1".to_string();
    stored.job.project.clone_from(&manifest.id);
    let text = jobs_file.map_or_else(
        || json!({ "version": 1, "jobs": [stored] }).to_string(),
        str::to_string,
    );
    fs::write(dir.join(JOBS_FILE), text).expect("jobs file");
    (dir, request)
}

fn ids_in(jobs: &ProviderJobs, project: &str) -> Vec<String> {
    let mut ids: Vec<String> = jobs.list(Some(project)).into_iter().map(|j| j.id).collect();
    ids.sort();
    ids
}

#[test]
fn a_project_synced_in_after_open_keeps_its_records_through_a_send() {
    let root = tempfile::tempdir().expect("dir");
    let (config, _) = workspace_with_job(root.path());
    let jobs = open_jobs(root.path(), &config);
    let (dir, request) = late_project(root.path(), &config, None);
    assert!(jobs.list(Some(&request.project)).is_empty(), "not loaded");

    let sent = jobs.send(&request, false, false).expect("the send");

    let mut expected = vec!["ember-1".to_string(), sent.id.clone()];
    expected.sort();
    assert_eq!(ids_in(&jobs, &request.project), expected, "listed");
    let mut saved = saved_ids(&dir.join(JOBS_FILE));
    saved.sort();
    assert_eq!(saved, expected, "the old record survives on disk");
    assert_ne!(sent.id, "ember-1");
}

#[test]
fn a_project_whose_manifest_failed_at_open_keeps_its_records_through_a_send() {
    let root = tempfile::tempdir().expect("dir");
    let (config, _) = workspace_with_job(root.path());
    let (dir, request) = late_project(root.path(), &config, None);
    let manifest = dir.join("project.json");
    let good = fs::read_to_string(&manifest).expect("manifest");
    // A half-synced manifest: the project is skipped as the workspace opens.
    fs::write(&manifest, "{ \"id\": ").expect("broken");
    let jobs = open_jobs(root.path(), &config);
    assert!(jobs.list(Some(&request.project)).is_empty(), "skipped");

    fs::write(&manifest, good).expect("manifest reads again");
    let sent = jobs.send(&request, false, false).expect("the send");

    let mut expected = vec!["ember-1".to_string(), sent.id];
    expected.sort();
    assert_eq!(ids_in(&jobs, &request.project), expected);
    let mut saved = saved_ids(&dir.join(JOBS_FILE));
    saved.sort();
    assert_eq!(saved, expected);
}

#[test]
fn a_project_whose_manifest_still_fails_takes_no_change_until_it_reads() {
    let root = tempfile::tempdir().expect("dir");
    let (config, _) = workspace_with_job(root.path());
    let (dir, request) = late_project(root.path(), &config, None);
    let manifest = dir.join("project.json");
    let good = fs::read_to_string(&manifest).expect("manifest");
    fs::write(&manifest, "{ \"id\": ").expect("broken");
    let jobs = open_jobs(root.path(), &config);
    let before = fs::read_to_string(dir.join(JOBS_FILE)).expect("jobs file");

    let refused = jobs.ensure_saves(&request.project);
    assert!(
        refused.is_err(),
        "nothing goes through while the manifest fails"
    );
    assert!(jobs.clear_finished(&request.project).is_err());
    assert_eq!(
        fs::read_to_string(dir.join(JOBS_FILE)).expect("jobs file"),
        before,
        "the saved records are untouched"
    );

    fs::write(&manifest, good).expect("manifest reads again");
    jobs.ensure_saves(&request.project)
        .expect("writable once it reads");
    assert_eq!(ids_in(&jobs, &request.project), vec!["ember-1".to_string()]);
}

#[test]
fn a_file_that_cannot_load_on_first_touch_freezes_the_project() {
    for (what, text) in unreadable_files() {
        let root = tempfile::tempdir().expect("dir");
        let (config, _) = workspace_with_job(root.path());
        let jobs = open_jobs(root.path(), &config);
        let (dir, request) = late_project(root.path(), &config, Some(&text));
        let file = dir.join(JOBS_FILE);

        let refused = jobs.send(&request, false, false).expect_err(what);
        assert!(
            refused.to_string().contains("kept as they are"),
            "{what}: {refused}"
        );
        assert_eq!(fs::read_to_string(&file).expect("read"), text, "{what}");

        // The file reads again while open: still frozen until a reopen.
        let stored = serde_json::to_value(meshy_job("failed", json!({}))).expect("stored");
        let restored = json!({ "version": 1, "jobs": [stored] }).to_string();
        fs::write(&file, &restored).expect("restored");
        assert!(jobs.send(&request, false, false).is_err(), "{what}");
        jobs.clear_finished(&request.project).expect("clear");
        jobs.close();
        assert_eq!(fs::read_to_string(&file).expect("read"), restored, "{what}");

        let jobs = open_jobs(root.path(), &config);
        assert_eq!(ids_in(&jobs, &request.project).len(), 1, "{what}: loads");
    }
}

#[test]
fn a_cancel_deny_or_withdraw_is_refused_while_saving_is_paused() {
    let root = tempfile::tempdir().expect("dir");
    let (config, path) = workspace_with_job(root.path());
    let jobs = open_jobs(root.path(), &config);
    // A newer Maquette's file syncs in while the workspace is open.
    let newer = json!({ "version": 99, "jobs": [] }).to_string();
    fs::write(&path, &newer).expect("sync");

    let key = lantern();
    let attempts = [
        jobs.cancel(&key.project, &key.id),
        jobs.deny(&key.project, &key.id),
        jobs.withdraw(&key.project, &key.id),
    ];
    for attempt in attempts {
        let error = attempt.expect_err("refused");
        assert!(error.to_string().contains("kept as they are"), "{error}");
    }
    assert_eq!(fs::read_to_string(&path).expect("read"), newer);
}

#[test]
fn an_agent_change_that_cannot_be_saved_is_an_error() {
    let root = tempfile::tempdir().expect("dir");
    let (config, path) = workspace_with_job(root.path());
    let jobs = open_jobs(root.path(), &config);
    let newer = json!({ "version": 99, "jobs": [] }).to_string();
    fs::write(&path, &newer).expect("sync");
    let key: JobKey = lantern();

    let saved = update_saved(&jobs.shared, &key, |stored| {
        stored.job.message = Some("an agent's change".to_string());
        Ok(())
    });
    let error = saved.expect_err("not saved");
    assert!(error.to_string().contains("kept as they are"), "{error}");
    // The change stays in memory, and the file is not touched.
    let held: Value = serde_json::to_value(jobs.get(&key.project, &key.id)).expect("job");
    assert_eq!(held["message"], "an agent's change");
    assert_eq!(fs::read_to_string(&path).expect("read"), newer);

    // The plain update (job threads) keeps its old behaviour.
    update(&jobs.shared, &key, true, |_| Ok(())).expect("update");
}
