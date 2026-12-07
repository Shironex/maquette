//! Tests for Tripo Studio sends as an agent runs them: waiting, claiming,
//! reporting, delivering, failing and cancelling, a restart in the middle,
//! another agent taking over, and the ledger lines on the way.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::{STALE_CLAIM_MS, StudioError, StudioReport};
use crate::error::CoreResult;
use crate::jobs::store::STUDIO_RESUMED;
use crate::jobs::{
    CancelMode, JobKey, JobPhase, JobState, Options, Provider, ProviderJob, ProviderJobs,
    SendRequest, update,
};
use crate::ledger::{self, SpendOutcome, SpendSource};
use crate::presets::{PresetVariant, ProviderId};
use crate::secrets::MemoryStore;
use crate::studio::args::MULTIVIEW_TO_MODEL;
use crate::studio::{StudioStepKind, StudioTaskStatus};
use maquette_base::ports::TextureBake;
use maquette_base::tools::Toolbox;
use maquette_model::assets::{self, AssetKind, AssetStatus, NewAsset, Stage};
use maquette_model::project::{self, NewProject, ProjectTemplate};
use maquette_model::sends::{InboxAim, InboxPort, SendPorts};
use maquette_model::workspace::{self, WorkspaceConfig};

pub(super) const PROJECT: &str = "moon-island";
pub(super) const MODEL_TASK: &str = "3f0c6a52-0000-4000-8000-000000000001";
pub(super) const MODEL_ID: &str = "7a1b2c3d-0000-4000-8000-000000000002";
pub(super) const RIG_TASK: &str = "3f0c6a52-0000-4000-8000-000000000003";
pub(super) const RIGGED_ID: &str = "7a1b2c3d-0000-4000-8000-000000000004";

/// An inbox that remembers the kinds it was told.
#[derive(Default)]
pub(super) struct Inbox {
    kinds: Mutex<Vec<(String, AssetKind)>>,
}

impl InboxPort for Inbox {
    fn set_kind(
        &self,
        _: &Path,
        _: &WorkspaceConfig,
        file: &str,
        kind: AssetKind,
    ) -> CoreResult<()> {
        self.kinds
            .lock()
            .expect("kinds")
            .push((file.to_string(), kind));
        Ok(())
    }

    fn set_aim(
        &self,
        _: &Path,
        _: &WorkspaceConfig,
        _: &str,
        _: Option<InboxAim>,
    ) -> CoreResult<()> {
        Ok(())
    }

    fn path_of(&self, _: &Path, _: &WorkspaceConfig, file: &str) -> CoreResult<String> {
        Ok(file.to_string())
    }
}

impl TextureBake for Inbox {
    fn bake(&self, _: &Path, _: &Path, _: &Path, _: &Toolbox) -> CoreResult<PathBuf> {
        panic!("nothing here bakes");
    }
}

pub(super) struct World {
    _dir: tempfile::TempDir,
    pub(super) root: PathBuf,
    pub(super) config: WorkspaceConfig,
    pub(super) jobs: ProviderJobs,
    pub(super) inbox: Arc<Inbox>,
}

impl World {
    pub(super) fn new() -> Self {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().to_path_buf();
        let config = workspace::create(&root, &WorkspaceConfig::default()).expect("workspace");
        let manifest = project::create(
            &root,
            &config.layout,
            NewProject {
                name: "Moon Island".into(),
                template: ProjectTemplate::FloatingDiorama,
                target: Default::default(),
                game: None,
                site_repo: None,
                source_folder: None,
            },
        )
        .expect("project");
        assert_eq!(manifest.id, PROJECT);
        project::modify(&root, &config.layout, PROJECT, |m| {
            for (name, kind) in [
                ("Stone lantern", AssetKind::Prop),
                ("Hero", AssetKind::Character),
            ] {
                assets::add(
                    m,
                    NewAsset {
                        name: name.into(),
                        kind,
                        stage: Stage::Refs,
                    },
                )?;
            }
            Ok(())
        })
        .expect("assets");
        let refs = project::dir(&root, &config.layout, PROJECT)
            .expect("dir")
            .join("refs");
        fs::create_dir_all(&refs).expect("refs");
        for name in ["front.png", "left.png"] {
            fs::write(refs.join(name), b"\x89PNG\r\n\x1a\nfake").expect("image");
        }
        let inbox = Arc::new(Inbox::default());
        let jobs = ProviderJobs::new(
            Arc::new(MemoryStore::default()),
            Options::default(),
            SendPorts {
                inbox: Arc::clone(&inbox) as Arc<dyn InboxPort>,
                bake: Arc::clone(&inbox) as Arc<dyn TextureBake>,
            },
            |_| {},
        );
        jobs.open_workspace(&root, &config);
        Self {
            _dir: dir,
            root,
            config,
            jobs,
            inbox,
        }
    }

    pub(super) fn send(&self, asset: &str, variant: PresetVariant, approval: bool) -> ProviderJob {
        let request = SendRequest {
            project: PROJECT.to_string(),
            asset: asset.to_string(),
            provider: Provider::TripoStudio,
            // Ignored: Tripo Studio always starts from Tripo's presets.
            service: ProviderId::Meshy,
            variant,
            images: vec!["refs/front.png".into(), "refs/left.png".into()],
            tripo: None,
            meshy: None,
            prompt: None,
            redo_of: None,
            studio: None,
            tripo_studio: None,
        };
        self.jobs.send(&request, approval, approval).expect("send")
    }

    pub(super) fn glb(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.root.join(name);
        fs::write(&path, bytes).expect("glb");
        path
    }

    pub(super) fn asset_status(&self, asset: &str) -> AssetStatus {
        let manifest = project::load(&self.root, &self.config.layout, PROJECT).expect("load");
        assets::find(&manifest, asset).expect("asset").status
    }

    pub(super) fn spends(&self) -> Vec<ledger::Spend> {
        ledger::read(&self.root).expect("ledger").spends
    }
}

pub(super) fn report(kind: StudioStepKind, task: &str, status: StudioTaskStatus) -> StudioReport {
    StudioReport {
        kind,
        motion: None,
        task_id: task.to_string(),
        status,
        model_id: None,
        credits: None,
        progress: None,
    }
}

pub(super) fn model_done() -> StudioReport {
    StudioReport {
        model_id: Some(MODEL_ID.to_string()),
        ..report(StudioStepKind::Model, MODEL_TASK, StudioTaskStatus::Success)
    }
}

#[test]
fn a_studio_send_waits_for_an_agent_and_the_lane_never_starts_it() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    assert_eq!(job.state, JobState::WaitingForAgent);
    assert_eq!(job.service, ProviderId::Tripo);
    assert_eq!(job.cancel, CancelMode::Free);
    assert_eq!(job.estimate, Some(30.0), "HD, 2K texture, PBR");
    assert!(job.tripo_studio.is_some());
    assert!(job.summary().starts_with("Tripo Studio (agent), HD v3.1"));
    assert!(world.jobs.wait_idle(std::time::Duration::from_millis(50)));
    let job = world.jobs.get(PROJECT, &job.id).expect("job");
    assert_eq!(job.state, JobState::WaitingForAgent, "no thread took it");
    assert_eq!(world.asset_status("stone-lantern"), AssetStatus::Queued);
    assert_eq!(world.jobs.studio_jobs(Some(PROJECT)).len(), 1);
    // A second send of the same asset is refused while this one waits.
    let again = SendRequest {
        project: PROJECT.into(),
        asset: "stone-lantern".into(),
        provider: Provider::TripoStudio,
        service: ProviderId::Tripo,
        variant: PresetVariant::Prop,
        images: vec!["refs/front.png".into()],
        tripo: None,
        meshy: None,
        prompt: None,
        redo_of: None,
        studio: None,
        tripo_studio: None,
    };
    assert!(world.jobs.send(&again, false, false).is_err());
}

#[test]
fn an_agent_send_waits_for_approval_before_anyone_can_claim_it() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, true);
    assert_eq!(job.state, JobState::Approval);
    assert!(world.jobs.claim_studio(PROJECT, &job.id, false).is_err());
    let approved = world.jobs.approve(PROJECT, &job.id).expect("approve");
    assert_eq!(approved.state, JobState::WaitingForAgent);
    assert!(world.jobs.claim_studio(PROJECT, &job.id, false).is_ok());
}

#[test]
fn claim_report_and_deliver_land_the_model_in_the_inbox() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let claimed = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim");
    assert_eq!(claimed.job.state, JobState::Running);
    assert_eq!(claimed.job.phase, Some(JobPhase::Upload));
    assert_eq!(claimed.job.cancel, CancelMode::Agent);
    assert!(claimed.job.agent.as_ref().is_some_and(|a| a.claimed));
    assert_eq!(claimed.plan.model.tool, MULTIVIEW_TO_MODEL);
    assert!(
        claimed
            .plan
            .model
            .idempotency_key
            .starts_with(&format!("maq-{PROJECT}-{}-", job.id)),
        "{}",
        claimed.plan.model.idempotency_key
    );
    assert!(claimed.plan.views[0].path.is_absolute());
    assert_eq!(world.asset_status("stone-lantern"), AssetStatus::Running);
    assert!(
        world.spends().is_empty(),
        "nothing is charged before a task"
    );

    let running = world
        .jobs
        .report_studio(
            PROJECT,
            &job.id,
            &claimed.claim,
            &report(StudioStepKind::Model, MODEL_TASK, StudioTaskStatus::Running),
        )
        .expect("report");
    assert!(!running.cancelled);
    assert_eq!(running.job.phase, Some(JobPhase::Generate));
    let spends = world.spends();
    assert_eq!(spends.len(), 1);
    assert_eq!(spends[0].source, SpendSource::Subscription);
    assert_eq!(spends[0].outcome, SpendOutcome::Pending);
    assert_eq!(spends[0].task.as_deref(), Some(MODEL_TASK));
    assert_eq!(spends[0].credits, 30.0);

    let done = StudioReport {
        credits: Some(30.0),
        ..model_done()
    };
    world
        .jobs
        .report_studio(PROJECT, &job.id, &claimed.claim, &done)
        .expect("success");
    let file = world.glb("download.glb", &maquette_glb::fixture::clean_prop());
    let delivered = world
        .jobs
        .deliver_studio(PROJECT, &job.id, &claimed.claim, &file, &[], None)
        .expect("deliver");
    assert!(!delivered.unpacked);
    assert_eq!(delivered.job.state, JobState::Inbox);
    assert_eq!(delivered.inbox_file, format!("{}.glb", job.id));
    assert!(file.exists(), "the download is left where it was");
    let inbox = maquette_model::sends::inbox_dir(&world.root, &world.config);
    assert!(inbox.join(&delivered.inbox_file).is_file());
    assert_eq!(world.asset_status("stone-lantern"), AssetStatus::Review);
    assert!(
        world.inbox.kinds.lock().expect("kinds").is_empty(),
        "a prop"
    );
    let spends = world.spends();
    assert_eq!(spends.len(), 1);
    assert_eq!(spends[0].outcome, SpendOutcome::Succeeded);
    assert_eq!(spends[0].credits, 30.0);
    assert!(!spends[0].estimated, "the agent reported it");
    // Over: nothing more to report.
    assert!(
        world
            .jobs
            .report_studio(PROJECT, &job.id, &claimed.claim, &model_done())
            .is_err()
    );
}

#[test]
fn a_meshopt_model_is_unpacked_on_delivery() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let claim = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim")
        .claim;
    world
        .jobs
        .report_studio(PROJECT, &job.id, &claim, &model_done())
        .expect("report");
    let file = world.glb("packed.glb", &maquette_glb::fixture::meshopt_packed());
    let delivered = world
        .jobs
        .deliver_studio(PROJECT, &job.id, &claim, &file, &[], None)
        .expect("deliver");
    assert!(delivered.unpacked);
    let inbox = maquette_model::sends::inbox_dir(&world.root, &world.config);
    let landed = fs::read(inbox.join(&delivered.inbox_file)).expect("landed");
    let text = String::from_utf8_lossy(&landed);
    assert!(!text.contains("meshopt"), "the extension is gone");
    let report = maquette_glb::analyse::analyse_bytes(&landed, &world.root).expect("analyse");
    assert!(report.geometry_readable);
    // No figure from the agent: the reference estimate stands in.
    let spends = world.spends();
    assert_eq!(spends[0].credits, 30.0);
    assert!(spends[0].estimated);
}

#[test]
fn a_character_is_rigged_and_retargeted_before_it_lands() {
    let world = World::new();
    let job = world.send("hero", PresetVariant::Character, false);
    assert_eq!(
        job.estimate,
        Some(50.0),
        "HD, 2K, PBR and a rig; clips are free"
    );
    let claimed = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim");
    assert!(claimed.plan.rig.is_some());
    assert_eq!(claimed.plan.retarget.len(), 2);
    let claim = claimed.claim;
    let rig_running = report(StudioStepKind::Rig, RIG_TASK, StudioTaskStatus::Running);
    let early = world
        .jobs
        .report_studio(PROJECT, &job.id, &claim, &rig_running);
    assert!(early.is_err(), "the rig waits for the model");
    world
        .jobs
        .report_studio(PROJECT, &job.id, &claim, &model_done())
        .expect("model");
    let file = world.glb("hero.glb", &maquette_glb::fixture::character(false));
    let unrigged = world
        .jobs
        .deliver_studio(PROJECT, &job.id, &claim, &file, &[], None);
    assert!(
        unrigged.is_err(),
        "a send that asks for a rig delivers the rigged model"
    );
    let retarget = StudioReport {
        motion: Some("preset:idle".into()),
        ..report(
            StudioStepKind::Retarget,
            "3f0c6a52-0000-4000-8000-000000000009",
            StudioTaskStatus::Running,
        )
    };
    assert!(
        world
            .jobs
            .report_studio(PROJECT, &job.id, &claim, &retarget)
            .is_err()
    );
    let rigged = StudioReport {
        model_id: Some(RIGGED_ID.into()),
        ..report(StudioStepKind::Rig, RIG_TASK, StudioTaskStatus::Success)
    };
    let after_rig = world
        .jobs
        .report_studio(PROJECT, &job.id, &claim, &rigged)
        .expect("rig");
    assert_eq!(after_rig.job.phase, Some(JobPhase::Rig));
    let idle = StudioReport {
        status: StudioTaskStatus::Success,
        model_id: Some(RIGGED_ID.into()),
        ..retarget.clone()
    };
    let animated = world
        .jobs
        .report_studio(PROJECT, &job.id, &claim, &idle)
        .expect("idle");
    assert_eq!(animated.job.phase, Some(JobPhase::Animate));
    let unknown = StudioReport {
        motion: Some("preset:dance".into()),
        task_id: "3f0c6a52-0000-4000-8000-00000000000a".into(),
        ..idle.clone()
    };
    assert!(
        world
            .jobs
            .report_studio(PROJECT, &job.id, &claim, &unknown)
            .is_err()
    );
    let delivered = world
        .jobs
        .deliver_studio(PROJECT, &job.id, &claim, &file, &[], Some(52.0))
        .expect("deliver");
    let message = delivered.job.message.unwrap_or_default();
    assert!(message.contains("Without the clips walk"), "{message}");
    let kinds = world.inbox.kinds.lock().expect("kinds").clone();
    assert_eq!(
        kinds,
        vec![(delivered.inbox_file.clone(), AssetKind::Character)]
    );
    let run = delivered.job.agent.expect("run");
    assert!(!run.claimed, "the claim ends with the delivery");
    assert_eq!(run.steps.len(), 3);
    assert_eq!(world.spends()[0].credits, 52.0);
}

#[test]
fn one_agent_holds_a_send_until_it_goes_quiet() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let first = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim");
    let second = world.jobs.claim_studio(PROJECT, &job.id, false);
    assert!(
        matches!(second, Err(StudioError::Held(_))),
        "fresh claims hold"
    );
    let stray = world
        .jobs
        .report_studio(PROJECT, &job.id, "claim-wrong", &model_done());
    assert!(matches!(stray, Err(StudioError::Held(_))));

    // The first agent goes quiet for longer than a claim holds.
    update(
        &world.jobs.shared,
        &JobKey::new(PROJECT, &job.id),
        true,
        |stored| {
            let studio = stored.chain.studio.as_mut().expect("studio");
            studio.seen_ms = studio.seen_ms.map(|t| t - STALE_CLAIM_MS - 1.0);
            Ok(())
        },
    )
    .expect("age the claim");
    let taken = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("take over");
    assert!(taken.took_over);
    assert_ne!(taken.claim, first.claim);
    let late = world
        .jobs
        .report_studio(PROJECT, &job.id, &first.claim, &model_done());
    assert!(
        matches!(late, Err(StudioError::Held(_))),
        "the old claim is gone"
    );
    // And an explicit takeover works at once.
    let forced = world
        .jobs
        .claim_studio(PROJECT, &job.id, true)
        .expect("takeover");
    assert!(forced.took_over);
}

#[test]
fn a_restart_mid_task_hands_the_same_keys_and_tasks_back() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let claimed = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim");
    world
        .jobs
        .report_studio(
            PROJECT,
            &job.id,
            &claimed.claim,
            &report(StudioStepKind::Model, MODEL_TASK, StudioTaskStatus::Running),
        )
        .expect("report");

    // Maquette closes and opens again: providers.json is read anew.
    world.jobs.close();
    world.jobs.open_workspace(&world.root, &world.config);
    let resumed = world.jobs.get(PROJECT, &job.id).expect("job");
    assert_eq!(resumed.state, JobState::WaitingForAgent);
    assert_eq!(resumed.message.as_deref(), Some(STUDIO_RESUMED));
    let run = resumed.agent.expect("run");
    assert!(!run.claimed);
    assert_eq!(run.steps[0].task_id, MODEL_TASK);

    let again = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim again");
    assert_eq!(
        again.plan.model.idempotency_key,
        claimed.plan.model.idempotency_key
    );
    assert_eq!(
        again.job.phase,
        Some(JobPhase::Generate),
        "it picks up at the model"
    );
    // A second model task is refused: the agent recovers the first by key.
    let other = report(
        StudioStepKind::Model,
        "3f0c6a52-0000-4000-8000-0000000000ff",
        StudioTaskStatus::Running,
    );
    let refused = world
        .jobs
        .report_studio(PROJECT, &job.id, &again.claim, &other);
    let message = refused.expect_err("one model task").to_string();
    assert!(message.contains("idempotency key"), "{message}");
    world
        .jobs
        .report_studio(PROJECT, &job.id, &again.claim, &model_done())
        .expect("same task");
    let spends = world.spends();
    assert_eq!(spends.len(), 1, "one sent line, not two");
}

#[test]
fn a_cancel_reaches_the_agent_on_its_next_report() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let claim = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim")
        .claim;
    world
        .jobs
        .report_studio(
            PROJECT,
            &job.id,
            &claim,
            &report(StudioStepKind::Model, MODEL_TASK, StudioTaskStatus::Running),
        )
        .expect("report");
    let cancelled = world.jobs.cancel(PROJECT, &job.id).expect("cancel");
    assert_eq!(cancelled.state, JobState::Cancelled);
    assert!(
        cancelled
            .message
            .unwrap_or_default()
            .contains("next report")
    );
    let next = world
        .jobs
        .report_studio(
            PROJECT,
            &job.id,
            &claim,
            &report(StudioStepKind::Model, MODEL_TASK, StudioTaskStatus::Running),
        )
        .expect("report after cancel");
    assert!(next.cancelled);
    assert_eq!(next.cancel_tasks, vec![MODEL_TASK.to_string()]);
    let file = world.glb("late.glb", &maquette_glb::fixture::clean_prop());
    assert!(
        world
            .jobs
            .deliver_studio(PROJECT, &job.id, &claim, &file, &[], None)
            .is_err()
    );
    let spends = world.spends();
    assert_eq!(spends[0].outcome, SpendOutcome::Cancelled);
    assert_eq!(spends[0].credits, 0.0, "the model task never finished");
}

#[test]
fn a_waiting_send_cancels_for_free() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let cancelled = world.jobs.cancel(PROJECT, &job.id).expect("cancel");
    assert_eq!(cancelled.state, JobState::Cancelled);
    assert_eq!(
        cancelled.message.as_deref(),
        Some("Cancelled. Nothing was spent.")
    );
    assert!(world.spends().is_empty());
}

#[test]
fn a_failure_before_any_task_charges_nothing() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let claim = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim")
        .claim;
    assert!(
        world
            .jobs
            .fail_studio(PROJECT, &job.id, &claim, "  ", None)
            .is_err()
    );
    let failed = world
        .jobs
        .fail_studio(
            PROJECT,
            &job.id,
            &claim,
            "the upload grant was refused",
            None,
        )
        .expect("fail");
    assert_eq!(failed.state, JobState::Failed);
    assert_eq!(
        failed.message.as_deref(),
        Some("Tripo Studio: the upload grant was refused")
    );
    assert_eq!(world.asset_status("stone-lantern"), AssetStatus::Failed);
    assert!(world.spends().is_empty());
}

#[test]
fn a_failure_after_the_model_keeps_what_the_model_cost() {
    let world = World::new();
    let job = world.send("hero", PresetVariant::Character, false);
    let claim = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim")
        .claim;
    world
        .jobs
        .report_studio(PROJECT, &job.id, &claim, &model_done())
        .expect("model");
    let rig_failed = report(StudioStepKind::Rig, RIG_TASK, StudioTaskStatus::Failed);
    world
        .jobs
        .report_studio(PROJECT, &job.id, &claim, &rig_failed)
        .expect("rig failed");
    world
        .jobs
        .fail_studio(PROJECT, &job.id, &claim, "the rig failed in Studio", None)
        .expect("fail");
    let spends = world.spends();
    assert_eq!(spends[0].outcome, SpendOutcome::Failed);
    assert_eq!(spends[0].credits, 30.0, "the model, not the rig");
}

#[test]
fn bad_reports_and_deliveries_are_refused() {
    let world = World::new();
    let job = world.send("stone-lantern", PresetVariant::Prop, false);
    let claim = world
        .jobs
        .claim_studio(PROJECT, &job.id, false)
        .expect("claim")
        .claim;
    let bad_id = report(
        StudioStepKind::Model,
        "not a task id!",
        StudioTaskStatus::Running,
    );
    assert!(
        world
            .jobs
            .report_studio(PROJECT, &job.id, &claim, &bad_id)
            .is_err()
    );
    let no_model_id = report(StudioStepKind::Model, MODEL_TASK, StudioTaskStatus::Success);
    assert!(
        world
            .jobs
            .report_studio(PROJECT, &job.id, &claim, &no_model_id)
            .is_err()
    );
    world
        .jobs
        .report_studio(PROJECT, &job.id, &claim, &model_done())
        .expect("model");
    let rig = report(StudioStepKind::Rig, RIG_TASK, StudioTaskStatus::Running);
    assert!(
        world
            .jobs
            .report_studio(PROJECT, &job.id, &claim, &rig)
            .is_err(),
        "a prop has no rig"
    );
    let text = world.glb("model.gltf", b"{}");
    assert!(
        world
            .jobs
            .deliver_studio(PROJECT, &job.id, &claim, &text, &[], None)
            .is_err()
    );
    let fake = world.glb("fake.glb", b"not a glb at all");
    assert!(
        world
            .jobs
            .deliver_studio(PROJECT, &job.id, &claim, &fake, &[], None)
            .is_err()
    );
    let missing = world.root.join("missing.glb");
    assert!(
        world
            .jobs
            .deliver_studio(PROJECT, &job.id, &claim, &missing, &[], None)
            .is_err()
    );
    // Still running after all of that.
    let job = world.jobs.get(PROJECT, &job.id).expect("job");
    assert_eq!(job.state, JobState::Running);
}
