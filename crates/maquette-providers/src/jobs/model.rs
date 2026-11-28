//! What a provider job is: its provider, state and phase, the record the
//! UI shows, the events it sends, and the remote chain saved to resume it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::ids::IdScope;
use crate::handoff::HandoffCard;
use crate::handoff::options::{StudioRig, StudioSettings};
use crate::presets::{MeshyPreset, PresetVariant, ProviderId, TripoPreset, TripoRigSpec};
use crate::split::{MeshySplit, SplitAfter, TripoSplit};
use crate::studio::{AgentRun, StudioStep, TripoStudioSettings};
use maquette_model::project::ProjectManifest;
// How a model gets made and the link to its send are shared with the inbox,
// so they live in the sends module; this keeps the old paths.
pub use maquette_model::sends::{InboxLink, Provider};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "kebab-case")]
pub enum JobState {
    /// An agent asked; it waits for you before spending credits.
    Approval,
    Queued,
    Running,
    /// By hand: waiting for your model.
    Waiting,
    /// Tripo Studio: waiting for an agent to claim it. Once claimed it is
    /// Running, with the step in its phase.
    WaitingForAgent,
    /// The GLB is in the inbox, linked to the asset.
    Inbox,
    Accepted,
    Failed,
    Cancelled,
}

impl JobState {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Approval | Self::Queued | Self::Running | Self::Waiting | Self::WaitingForAgent
        )
    }
}

/// What the job is doing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "kebab-case")]
pub enum JobPhase {
    Upload,
    Generate,
    RigCheck,
    Rig,
    Animate,
    /// A split cutting the model into parts.
    Split,
    /// Tripo completing the parts a split cut.
    Complete,
    Download,
}

/// What Cancel would do, so the UI can say it before you press it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "kebab-case")]
pub enum CancelMode {
    /// Nothing was sent, so nothing is spent.
    Free,
    /// Meshy refunds a task that has not started; a started one refuses.
    Provider,
    /// By hand: stop waiting.
    StopWaiting,
    /// Tripo Studio: the agent running it is told on its next report and
    /// cancels its Studio task; a task Studio already finished is spent.
    Agent,
    /// Too late: Tripo has no cancel, or the job is over.
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ProviderJob {
    /// `<asset id>-<n>`, numbered in its project: with `project` it names
    /// one job, alone it can be a job of several projects. Also the handoff
    /// folder and the inbox file name.
    pub id: String,
    pub project: String,
    pub asset: String,
    pub asset_name: String,
    pub provider: Provider,
    /// The service whose settings it uses (for By hand, whose web app).
    pub service: ProviderId,
    pub variant: PresetVariant,
    /// Input images, relative to the project folder, front first.
    pub images: Vec<String>,
    /// The view each image goes as (`front`, `left`, ...), from the
    /// asset's tags. Older records have none: the images go in order.
    #[serde(default)]
    pub views: Vec<String>,
    pub tripo: Option<TripoPreset>,
    pub meshy: Option<MeshyPreset>,
    pub state: JobState,
    pub phase: Option<JobPhase>,
    /// 0 to 1.
    pub progress: f64,
    /// The provider's id of the current task.
    pub remote_id: Option<String>,
    /// Credits the provider reported, summed over the chain.
    pub credits: Option<f64>,
    pub created_at_ms: f64,
    pub started_at_ms: Option<f64>,
    pub finished_at_ms: Option<f64>,
    /// Why it failed or stopped, or a note on how it went.
    pub message: Option<String>,
    /// The file name in the inbox once the model is there.
    pub inbox_file: Option<String>,
    /// By hand: the handoff folder (absolute).
    pub handoff: Option<String>,
    pub card: Option<HandoffCard>,
    /// The asset version it became.
    pub version: Option<u32>,
    pub via_agent: bool,
    pub cancel: CancelMode,
    /// The batch it was sent with, if any; one handoff checklist each.
    pub batch: Option<String>,
    /// Meshy only: the text that guides the texture.
    #[serde(default)]
    pub prompt: Option<String>,
    /// The send this one redoes, from the Inbox.
    #[serde(default)]
    pub redo_of: Option<String>,
    /// What the price lists say it should cost, before the provider reports.
    #[serde(default)]
    pub estimate: Option<f64>,
    /// Set for a split into parts of an asset's model, instead of a model
    /// made from images.
    #[serde(default)]
    pub split: Option<SplitJob>,
    /// By hand on Tripo: the Studio tab and rig the card asks for. Older
    /// records have none.
    #[serde(default)]
    pub studio: Option<StudioSettings>,
    /// Set for painting a version again on Meshy; `prompt` holds the words.
    #[serde(default)]
    pub retexture: Option<RetextureJob>,
    /// Turned down in Maquette while it waited for approval: nothing went
    /// to the provider and nothing was spent.
    #[serde(default)]
    pub denied: bool,
    /// Tripo Studio only: what the agent asks the Studio MCP for.
    #[serde(default)]
    pub tripo_studio: Option<TripoStudioSettings>,
    /// Tripo Studio only: who holds it and the Studio tasks reported so
    /// far. Filled from the saved chain when the job is read.
    #[serde(default)]
    pub agent: Option<AgentRun>,
}

impl ProviderJob {
    /// The name a By hand send's model is expected under, without an
    /// extension: the one its card was handed out with, which stays as it
    /// is for as long as the send lives. A card from before export names
    /// (it has none) waits for the older form, from the id. `None` for a
    /// Tripo or Meshy send, which nobody saves by hand.
    pub fn export_name(&self) -> Option<String> {
        if self.provider != Provider::ByHand {
            return None;
        }
        let handed = self
            .card
            .as_ref()
            .map(|card| card.export_name.as_str())
            .filter(|name| !name.is_empty());
        Some(handed.map_or_else(
            || crate::naming::legacy_stem(&self.id, &self.asset, self.service),
            str::to_string,
        ))
    }

    /// The settings in a few words, for an approval prompt: "Tripo H3.1,
    /// 2 images as multi-view, rig with Mixamo, 2 animations".
    pub fn summary(&self) -> String {
        if let Some(retexture) = &self.retexture {
            return format!("Meshy re-texture of v{}", retexture.from_version);
        }
        if let Some(split) = &self.split {
            return format!(
                "{} of {}",
                crate::split::summary(split.tripo.as_ref(), split.meshy.as_ref()),
                split.source_label()
            );
        }
        let images = match self.images.len() {
            1 => "1 image".to_string(),
            n => format!("{n} images"),
        };
        let mut parts = Vec::new();
        match (self.provider, &self.tripo, &self.meshy) {
            (Provider::Tripo, Some(t), _) => {
                parts.push(format!("Tripo {}", crate::catalog::tripo_label(&t.model)));
                let multi = t.multi_view && self.images.len() >= 2;
                parts.push(if multi {
                    format!("{images} as multi-view")
                } else {
                    images
                });
                if t.face_limit > 0 {
                    parts.push(format!("{} faces", crate::presets::group(t.face_limit)));
                }
                if t.rig {
                    parts.push(match t.rig_spec {
                        TripoRigSpec::Mixamo => "rig with Mixamo".to_string(),
                        TripoRigSpec::Tripo => "rig".to_string(),
                        TripoRigSpec::Vrm => "rig with VRM names".to_string(),
                    });
                    match t.animations.len().min(5) {
                        0 => {}
                        1 => parts.push("1 animation".to_string()),
                        n => parts.push(format!("{n} animations")),
                    }
                }
            }
            (Provider::Meshy, _, Some(m)) => {
                parts.push(format!(
                    "Meshy {}",
                    crate::catalog::meshy_label(&m.ai_model)
                ));
                let multi = m.multi_view && self.images.len() >= 2 && !m.smart_topology();
                parts.push(if multi {
                    format!("{images} as multi-view")
                } else {
                    images
                });
                if m.should_remesh || m.smart_topology() {
                    parts.push(format!(
                        "{} polygons",
                        crate::presets::group(m.target_polycount)
                    ));
                }
                if m.rig {
                    parts.push("rig".to_string());
                }
            }
            (Provider::TripoStudio, _, _) => {
                parts.push("Tripo Studio (agent)".to_string());
                if let Some(studio) = &self.tripo_studio {
                    parts.push(studio.model.label().to_string());
                }
                parts.push(if self.images.len() >= 2 {
                    format!("{images} as multi-view")
                } else {
                    images
                });
                if let Some(studio) = &self.tripo_studio {
                    if studio.face_limit > 0 {
                        parts.push(format!(
                            "{} faces",
                            crate::presets::group(studio.face_limit)
                        ));
                    }
                    if studio.rig.is_some() {
                        parts.push("rig".to_string());
                    }
                    match studio.animations().len() {
                        0 => {}
                        1 => parts.push("1 animation".to_string()),
                        n => parts.push(format!("{n} animations")),
                    }
                }
            }
            (Provider::ByHand, Some(_), _) if self.service == ProviderId::Tripo => {
                parts.push("By hand on Tripo Studio".to_string());
                if let Some(studio) = self.studio {
                    parts.push(studio.mesh.label().to_string());
                }
                parts.push(if self.images.len() >= 2 {
                    format!("{images} as multi-view")
                } else {
                    images
                });
                match self.studio.map(|s| s.rig) {
                    Some(StudioRig::None) | None => {}
                    Some(rig) => parts.push(format!("{} rig", rig.label())),
                }
            }
            (provider, _, _) => {
                parts.push(provider.label().to_string());
                parts.push(images);
            }
        }
        parts.join(", ")
    }
}

/// A split into parts: the model it cuts, its settings and what happens
/// to the texture once it lands.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SplitJob {
    /// The asset version it splits, or (from the Inbox) the inbox model.
    pub from_version: Option<u32>,
    pub from_item: Option<String>,
    pub tripo: Option<TripoSplit>,
    pub meshy: Option<MeshySplit>,
    /// The provider task that made the model, when the provider takes it
    /// by its task; `None` uploads the file (Tripo only).
    pub input_task: Option<String>,
    /// Texture images the model had before the split.
    pub textures_before: u32,
    /// Whether the split kept the texture, once it is in.
    pub texture_kept: Option<bool>,
    /// The texture bake back from the model it was split from.
    pub bake: Option<BakeBack>,
    /// What to do about the texture Meshy drops.
    #[serde(default)]
    pub after: SplitAfter,
    /// The words for a re-texture, when that was the choice.
    #[serde(default)]
    pub texture_prompt: Option<String>,
}

/// Painting one version of an asset again on Meshy.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RetextureJob {
    /// The version it paints; that version stays as it is.
    pub from_version: u32,
}

impl SplitJob {
    /// "v2", or "the Inbox model" for one not accepted yet.
    pub fn source_label(&self) -> String {
        match self.from_version {
            Some(v) => format!("v{v}"),
            None => "the Inbox model".to_string(),
        }
    }
}

/// Where a bake back is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "kebab-case")]
pub enum BakeState {
    /// Tripo dropped the texture: a bake back is offered, not run.
    Offered,
    /// Runs as soon as Blender is free (Meshy, always).
    Scheduled,
    Running,
    Done,
    Failed,
}

/// Baking the texture of the model a split came from onto its parts, in
/// headless Blender. Free; the untextured version stays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BakeBack {
    pub state: BakeState,
    /// The split's own version, the parts it bakes onto.
    pub onto: u32,
    /// The version the bake made.
    pub version: Option<u32>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ProviderEvent {
    Job {
        job: Box<ProviderJob>,
    },
    /// An asset moved or changed status.
    Project {
        project: ProjectManifest,
    },
}

/// The remote side of a job, saved so a restart picks it up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Chain {
    /// Set just before the create call. With no task id after a restart,
    /// the create may or may not have reached the provider. Cleared again
    /// when the create failed in a way that proves it made no task.
    pub(super) sending: bool,
    pub(super) model_task: Option<String>,
    /// Meshy: which endpoint the model task lives under.
    pub(super) meshy_kind: Option<String>,
    pub(super) rig_check_task: Option<String>,
    pub(super) rig_type: Option<String>,
    pub(super) riggable: Option<bool>,
    pub(super) rig_task: Option<String>,
    pub(super) retarget_task: Option<String>,
    /// Tripo: the part completion after a split.
    pub(super) complete_task: Option<String>,
    /// Credits per task id, so a resumed poll does not count twice.
    pub(super) credits: BTreeMap<String, f64>,
    /// Cancelled on the provider before its model task was charged, so the
    /// credits come back.
    pub(super) refunded: bool,
    /// Tripo Studio: the agent's claim and the tasks it reported. Left out
    /// of the file for every other send, so older records save as read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) studio: Option<StudioChain>,
}

/// The agent side of a Tripo Studio job. `model_task` above holds the model
/// step's task id too, so the ledger and Cancel read it as for any send.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct StudioChain {
    /// Random, made when the send was created and kept with it: the
    /// idempotency keys are made from it, so they stay the same across a
    /// restart, a claim again and a takeover, and no other send, even of a
    /// job id used before, shares them. Empty only on a record from before
    /// it; the first claim fills it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(super) nonce: String,
    /// The token the agent that holds the job passes back; `None` while no
    /// agent holds it.
    pub(super) claim: Option<String>,
    pub(super) claimed_at_ms: Option<f64>,
    /// The holder's last claim, report or delivery.
    pub(super) seen_ms: Option<f64>,
    pub(super) steps: Vec<StudioStep>,
}

impl StudioChain {
    /// A chain for a send just created, with its nonce.
    pub(super) fn new() -> Self {
        Self {
            nonce: crate::studio::keys::new_nonce(),
            ..Self::default()
        }
    }

    /// True once an agent has claimed the send or reported a task: before
    /// that the chain holds only the nonce, and the job has no run to show.
    pub(super) fn started(&self) -> bool {
        self.claimed_at_ms.is_some() || self.claim.is_some() || !self.steps.is_empty()
    }

    pub(super) fn run(&self) -> AgentRun {
        AgentRun {
            claimed: self.claim.is_some(),
            claimed_at_ms: self.claimed_at_ms,
            last_report_ms: self.seen_ms,
            steps: self.steps.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Stored {
    #[serde(serialize_with = "saved_job")]
    pub(super) job: ProviderJob,
    #[serde(default)]
    pub(super) chain: Chain,
    /// How its id was numbered. Left out of the file for a job from the
    /// older numbering, so such a record is written back as it was read.
    #[serde(default, skip_serializing_if = "IdScope::is_workspace")]
    pub(super) scope: IdScope,
}

/// A job as `providers.json` keeps it: without the Tripo Studio fields
/// when they are empty, so a record from before them is written back as it
/// was read, and without the agent's run, which the chain holds.
fn saved_job<S: serde::Serializer>(job: &ProviderJob, out: S) -> Result<S::Ok, S::Error> {
    let mut value = serde_json::to_value(job).map_err(serde::ser::Error::custom)?;
    if let Some(fields) = value.as_object_mut() {
        fields.remove("agent");
        if fields
            .get("tripoStudio")
            .is_some_and(serde_json::Value::is_null)
        {
            fields.remove("tripoStudio");
        }
    }
    value.serialize(out)
}

impl Stored {
    /// A job sent now: numbered in its project.
    pub(super) fn new(job: ProviderJob) -> Self {
        let mut chain = Chain::default();
        if job.provider == Provider::TripoStudio {
            chain.studio = Some(StudioChain::new());
        }
        Self {
            job,
            chain,
            scope: IdScope::Project,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct JobsFile {
    pub(super) version: u32,
    pub(super) jobs: Vec<Stored>,
}
