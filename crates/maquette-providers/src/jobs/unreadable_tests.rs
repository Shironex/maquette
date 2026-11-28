//! Tests for a `providers.json` this Maquette cannot read: it is kept as
//! it is, never overwritten with the job list, and saves pick up again only
//! when that is safe.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use serde_json::json;

use super::save_tests::{
    Unused, add_asset, lantern, one_job, saved_ids, unreadable_files, workspace_with_job,
};
use super::tests::meshy_job;
use super::{Options, ProviderJobs, update};
use crate::secrets::MemoryStore;
use maquette_model::sends::{InboxPort, SendPorts};
use maquette_model::workspace::WorkspaceConfig;

#[test]
fn an_unreadable_jobs_file_is_kept_as_it_is_and_takes_no_new_send() {
    for (what, text) in unreadable_files() {
        let root = tempfile::tempdir().expect("dir");
        let (config, path) = workspace_with_job(root.path());
        let request = add_asset(root.path(), &config);
        fs::write(&path, &text).expect("the file");
        let unused = Arc::new(Unused);
        let jobs = ProviderJobs::new(
            Arc::new(MemoryStore::default()),
            Options::default(),
            SendPorts {
                inbox: Arc::clone(&unused) as Arc<dyn InboxPort>,
                bake: unused,
            },
            |_| {},
        );
        jobs.open_workspace(root.path(), &config);
        assert!(jobs.list(None).is_empty(), "{what}: nothing loads");

        let refused = jobs.send(&request, false, false).expect_err(what);
        assert!(
            refused.to_string().contains("kept as they are"),
            "{what}: {refused}"
        );
        // Neither a clear nor a close writes the file over.
        jobs.clear_finished("moon-island").expect("clear");
        jobs.close();
        assert_eq!(fs::read_to_string(&path).expect("read"), text, "{what}");
    }
}

#[test]
fn a_jobs_file_that_turns_unreadable_while_open_is_not_overwritten() {
    let root = tempfile::tempdir().expect("dir");
    let (jobs, _, path) = one_job(root.path());
    // A newer Maquette on another computer syncs its file in.
    let newer = json!({ "version": 99, "jobs": [{ "job": "from the future" }] }).to_string();
    fs::write(&path, &newer).expect("sync");
    update(&jobs.shared, &lantern(), true, |stored| {
        stored.job.message = Some("a change here".to_string());
        Ok(())
    })
    .expect("update");
    jobs.clear_finished("moon-island").expect("clear");
    assert_eq!(fs::read_to_string(&path).expect("read"), newer);
}

#[test]
fn a_missing_or_empty_jobs_file_is_written() {
    let root = tempfile::tempdir().expect("dir");
    let (jobs, _, path) = one_job(root.path());
    fs::write(&path, "  \n").expect("emptied");
    update(&jobs.shared, &lantern(), true, |stored| {
        stored.job.message = Some("saved".to_string());
        Ok(())
    })
    .expect("update");
    assert_eq!(saved_ids(&path), ["lantern-1"]);
    fs::remove_file(&path).expect("removed");
    update(&jobs.shared, &lantern(), true, |stored| {
        stored.job.message = Some("saved again".to_string());
        Ok(())
    })
    .expect("update");
    assert_eq!(saved_ids(&path), ["lantern-1"]);
}

/// Jobs on the workspace `root`, as the app opens it.
pub(super) fn open_jobs(root: &Path, config: &WorkspaceConfig) -> ProviderJobs {
    let unused = Arc::new(Unused);
    let jobs = ProviderJobs::new(
        Arc::new(MemoryStore::default()),
        Options::default(),
        SendPorts {
            inbox: Arc::clone(&unused) as Arc<dyn InboxPort>,
            bake: unused,
        },
        |_| {},
    );
    jobs.open_workspace(root, config);
    jobs
}

/// What the file holds once it reads again, as a person restoring it from
/// the sync history (or a lock on it letting go) leaves it.
fn restored(path: &Path) -> String {
    let stored = serde_json::to_value(meshy_job("failed", json!({}))).expect("stored");
    let text = json!({ "version": 1, "jobs": [stored] }).to_string();
    fs::write(path, &text).expect("restored");
    text
}

/// Every way the file can be unreadable as the workspace opens, with a way
/// to put the right one back: the saved records must then survive whatever
/// the open workspace does next, until a reopen loads them.
#[test]
fn records_not_loaded_at_open_are_not_wiped_when_the_file_reads_again() {
    // A damaged file, a newer one, and an IO error (a folder where the file
    // should be: reading it fails with something other than not found).
    type Break = Box<dyn Fn(&Path)>;
    let mut cases: Vec<(&str, Break)> = Vec::new();
    for (what, text) in unreadable_files() {
        cases.push((
            what,
            Box::new(move |path: &Path| fs::write(path, &text).expect("the file")),
        ));
    }
    cases.push((
        "io error",
        Box::new(|path: &Path| {
            fs::remove_file(path).expect("removed");
            fs::create_dir(path).expect("a folder in the way");
        }),
    ));

    for (what, break_it) in &cases {
        let root = tempfile::tempdir().expect("dir");
        let (config, path) = workspace_with_job(root.path());
        let request = add_asset(root.path(), &config);
        break_it(&path);
        let jobs = open_jobs(root.path(), &config);
        assert!(jobs.list(None).is_empty(), "{what}: nothing loaded");

        // The file reads again while the workspace is still open.
        if path.is_dir() {
            fs::remove_dir(&path).expect("folder gone");
        }
        let text = restored(&path);

        // A send is refused, and says to reopen.
        let refused = jobs.send(&request, false, false).expect_err(what);
        let message = refused.to_string();
        assert!(message.contains("kept as they are"), "{what}: {message}");
        assert!(message.contains("reopen"), "{what}: {message}");
        // Neither a clear nor a close writes the restored file over.
        jobs.clear_finished("moon-island").expect("clear");
        jobs.close();
        assert_eq!(fs::read_to_string(&path).expect("read"), text, "{what}");

        // A reopen loads the restored records, and saving works again.
        let jobs = open_jobs(root.path(), &config);
        assert_eq!(jobs.list(None).len(), 1, "{what}: the records load");
        update(&jobs.shared, &lantern(), true, |stored| {
            stored.job.message = Some("saved after the reopen".to_string());
            Ok(())
        })
        .expect("update");
        assert_eq!(saved_ids(&path), ["lantern-1"], "{what}");
        assert!(
            fs::read_to_string(&path)
                .expect("read")
                .contains("saved after the reopen"),
            "{what}"
        );
    }
}
