//! How far an agent has taken a Tripo Studio send: who holds it and each
//! Studio task it reported, with the model id a finished step handed on.
//! It is saved with the job, so a restart or a second agent picks up the
//! same tasks instead of paying for new ones.

use serde::{Deserialize, Serialize};

/// A step of a Tripo Studio send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "kebab-case")]
pub enum StudioStepKind {
    /// Image or multiview to model.
    Model,
    Rig,
    /// One clip retargeted onto the rig.
    Retarget,
}

/// Where a Studio task is, as the agent reported it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "kebab-case")]
pub enum StudioTaskStatus {
    /// Accepted, queued or running in Studio.
    Running,
    Success,
    Failed,
    Cancelled,
}

impl StudioTaskStatus {
    /// True once the task will not change again.
    pub fn is_over(self) -> bool {
        !matches!(self, Self::Running)
    }
}

/// One Studio task of a send.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StudioStep {
    pub kind: StudioStepKind,
    /// For a retarget: the motion as the send asked for it.
    #[serde(default)]
    pub motion: Option<String>,
    /// The idempotency key the task went with.
    pub key: String,
    pub task_id: String,
    pub status: StudioTaskStatus,
    /// The model it made, once it succeeded.
    #[serde(default)]
    pub model_id: Option<String>,
    /// Credits the agent reported for it.
    #[serde(default)]
    pub credits: Option<f64>,
    /// 0 to 1, when the agent reported it.
    #[serde(default)]
    pub progress: Option<f64>,
    pub updated_at_ms: f64,
}

/// What the app shows of an agent's run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentRun {
    /// True while an agent holds the send.
    pub claimed: bool,
    pub claimed_at_ms: Option<f64>,
    /// The agent's last report, claim or delivery.
    pub last_report_ms: Option<f64>,
    pub steps: Vec<StudioStep>,
}
