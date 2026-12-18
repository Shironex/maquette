//! Tools an agent with the Tripo Studio MCP uses to run Tripo Studio sends.
//! Maquette cannot call Tripo Studio itself, so the agent claims a send,
//! makes the Studio calls Maquette hands it (with one idempotency key per
//! step), reports each task, then delivers the GLB it downloaded or fails
//! the send. A person approved the credits before any agent can claim it.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use maquette_core::providers::{
    JobState, ProviderJob, STALE_CLAIM_MS, StudioClip, StudioError, StudioReport, StudioStepKind,
    StudioTaskStatus,
};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::{schemars, tool, tool_router};
use serde::Deserialize;
use serde_json::{Value, json};

use super::sending::job_value;
use super::{McpTools, Out, ToolError, respond, to_value, workspace};
use crate::mcp::hub::Hub;

/// The code of a send another agent holds.
const HELD: &str = "studio-job-held";

impl From<StudioError> for ToolError {
    fn from(err: StudioError) -> Self {
        match err {
            StudioError::Held(message) => Self {
                message,
                code: HELD.to_string(),
            },
            StudioError::Core(err) => err.into(),
        }
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ListStudioArgs {
    /// Only this project's sends. Left out, every project's.
    pub project: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClaimStudioArgs {
    /// The project the send is in.
    pub project: String,
    /// The job id, as list_studio_jobs returns it.
    pub id: String,
    /// Take the send over from the agent that holds it even though it was heard
    /// from in the last 10 minutes. Only when you know that agent stopped.
    #[serde(default)]
    pub takeover: bool,
}

/// One step of a Tripo Studio send.
#[derive(Debug, Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum StepArg {
    Model,
    Rig,
    Retarget,
}

/// A Studio task's status.
#[derive(Debug, Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum TaskStatusArg {
    Running,
    Success,
    Failed,
    Cancelled,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReportStudioArgs {
    /// The project the send is in.
    pub project: String,
    /// The job id.
    pub id: String,
    /// The claim claim_studio_job returned.
    pub claim: String,
    /// "model", "rig" or "retarget".
    pub step: StepArg,
    /// Retarget only: the motion as the plan's retarget entry names it (its motion
    /// field, for example "preset:walk").
    pub motion: Option<String>,
    /// The Studio task id the call returned.
    pub task_id: String,
    /// "running", "success", "failed" or "cancelled", from tripo_get_model_task.
    pub status: TaskStatusArg,
    /// On success: the task's result_model_id. Required for the model and the rig.
    pub model_id: Option<String>,
    /// Credits the task cost, when Studio says so.
    pub credits: Option<f64>,
    /// 0 to 1 while it runs.
    pub progress: Option<f64>,
}

/// One retargeted clip delivered with the model.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudioClipArg {
    /// Absolute path of the clip's skeleton only .glb you downloaded (the
    /// retarget task's retarget_result.download_url, or its entry in
    /// tripo_get_model_asset's animations).
    pub path: String,
    /// The motion as the plan's retarget entry names it ("preset:walk"), or
    /// its short name ("walk").
    pub motion: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeliverStudioArgs {
    /// The project the send is in.
    pub project: String,
    /// The job id.
    pub id: String,
    /// The claim claim_studio_job returned.
    pub claim: String,
    /// Absolute path of the .glb you downloaded on this computer. Maquette copies it
    /// into the inbox and leaves the file where it is.
    pub path: String,
    /// The clips: one skeleton only .glb per retarget that succeeded, downloaded
    /// like the model. Studio keeps them apart from the rigged model, whose
    /// model_url has no animation; Maquette adds them to the model.
    #[serde(default)]
    pub clips: Vec<StudioClipArg>,
    /// What the whole send cost in Studio credits, when you know. Left out, the
    /// reference estimate stands in.
    pub credits: Option<f64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FailStudioArgs {
    /// The project the send is in.
    pub project: String,
    /// The job id.
    pub id: String,
    /// The claim claim_studio_job returned.
    pub claim: String,
    /// What went wrong, in a sentence a person can act on. Never a signed URL or
    /// an upload grant.
    pub reason: String,
    /// Credits Studio charged before it failed, when you know.
    pub credits: Option<f64>,
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// True when an agent may claim the send now without takeover.
fn claimable(job: &ProviderJob, now: f64) -> bool {
    match job.state {
        JobState::WaitingForAgent => true,
        JobState::Running => job.agent.as_ref().is_none_or(|run| {
            !run.claimed
                || run
                    .last_report_ms
                    .or(run.claimed_at_ms)
                    .is_none_or(|seen| now - seen >= STALE_CLAIM_MS)
        }),
        _ => false,
    }
}

/// A send with its Studio settings, for the Studio tools.
fn studio_value(hub: &Hub, job: &ProviderJob) -> Value {
    let mut out = job_value(hub, job);
    out["studioSettings"] = to_value(&job.tripo_studio);
    out["agent"] = to_value(&job.agent);
    out
}

const RULES: [&str; 7] = [
    "Upload each view: tripo_create_image_upload_grant with its contentType and size, PUT the bytes to the grant's URL with exactly the headers it lists, then put the grant's object_key in the model call under the view's arg.",
    "Make each call with the args given and fill in only the fill list. Keep the idempotency key: a retry with the same key returns the first task and never pays twice.",
    "After each call and each poll of tripo_get_model_task, report_studio_task with the task id and status. On an unknown outcome, tripo_get_model_task_by_idempotency_key with action recover_task; never call again with a new key.",
    "A retarget entry with lookup: find motion_id with tripo_list_motion_presets for that topology and name, then retarget the rigged model.",
    "When the last step succeeds, tripo_get_model_asset on the rigged (or, for a prop, the model) id, download model_url to a local .glb (curl --http2) and pass that path to deliver_studio_model.",
    "Clips: Studio keeps each retargeted clip as its own skeleton only .glb, and model_url has none. Download each successful retarget's retarget_result.download_url (or its entry in tripo_get_model_asset's animations) to a local .glb and pass them all in deliver_studio_model's clips as { path, motion }; the answer's clips says which arrived.",
    "Never log or repeat signed URLs, upload grants or object keys. On any failure you cannot fix, fail_studio_job with the reason.",
];

#[tool_router(router = studio_router, vis = "pub(super)")]
impl McpTools {
    #[tool(
        description = "List the Tripo Studio sends an agent can run: approved by a person and waiting-for-agent, or running under an agent's claim. Each carries its id, project, asset, studioSettings, estimate, agent (claimed, the last word from its agent and the Studio tasks it reported) and claimable: true when claim_studio_job takes it now (waiting, or its agent was quiet for 10 minutes). Only an agent that has the Tripo Studio MCP connected can run them; one without it leaves them alone. Reads only.",
        annotations(read_only_hint = true)
    )]
    async fn list_studio_jobs(&self, Parameters(args): Parameters<ListStudioArgs>) -> Out {
        let found = self
            .blocking(move |host, hub| {
                workspace(host)?;
                let now = now_ms();
                let jobs: Vec<Value> = host
                    .studio()
                    .studio_jobs(args.project.as_deref())
                    .iter()
                    .map(|job| {
                        let mut out = studio_value(hub, job);
                        out["claimable"] = json!(claimable(job, now));
                        out
                    })
                    .collect();
                Ok(json!({ "jobs": jobs }))
            })
            .await;
        respond(found)
    }

    #[tool(
        description = "Claim a Tripo Studio send to run it with your Tripo Studio MCP. Answers claim (pass it to every report_studio_task, deliver_studio_model and fail_studio_job), tookOver, the send, rules, and plan: views (each ref's absolute path, contentType and the model call arg its upload object key goes in), model (the Studio tool, its args with the idempotency key, and fill: the args you add, such as image_key), rig (or null) and retarget (one call per clip, its motion, lookup when motion_id must be found first, and clipFrom: where the clip's own .glb comes from, since deliver_studio_model takes it in clips). The keys are the same on every claim, so after a restart or a takeover the steps already reported are in agent.steps: recover those tasks by key, never start them again. Refused with code studio-job-held while another agent holds it and was heard from in the last 10 minutes, unless takeover. Run a few sends at a time, not more."
    )]
    async fn claim_studio_job(&self, Parameters(args): Parameters<ClaimStudioArgs>) -> Out {
        let found = self
            .blocking(move |host, hub| {
                let claimed = host.studio().claim_studio(
                    args.project.trim(),
                    args.id.trim(),
                    args.takeover,
                )?;
                let mut out = studio_value(hub, &claimed.job);
                out["claim"] = json!(claimed.claim);
                out["tookOver"] = json!(claimed.took_over);
                out["plan"] = to_value(&claimed.plan);
                out["rules"] = json!(RULES);
                Ok(out)
            })
            .await;
        respond(found)
    }

    #[tool(
        description = "Report one Tripo Studio task of a send you claimed: step (model, then rig, then each retarget), its task id and status, model_id on success (the task's result_model_id; required for the model and the rig), credits when Studio gives them and progress 0 to 1. Report right after each call and after each poll. The steps go in order: a rig only after the model succeeded, a retarget only after the rig. One task per step: another task id for a step already reported is refused, so recover it by its idempotency key instead. Answers the send and cancelled: when true, a person cancelled the send in Maquette, so cancel every id in cancelTasks with tripo_cancel_model_task and stop. Refused with code studio-job-held when the claim is no longer yours."
    )]
    async fn report_studio_task(&self, Parameters(args): Parameters<ReportStudioArgs>) -> Out {
        let found = self
            .blocking(move |host, hub| {
                let report = StudioReport {
                    kind: match args.step {
                        StepArg::Model => StudioStepKind::Model,
                        StepArg::Rig => StudioStepKind::Rig,
                        StepArg::Retarget => StudioStepKind::Retarget,
                    },
                    motion: args.motion,
                    task_id: args.task_id.trim().to_string(),
                    status: match args.status {
                        TaskStatusArg::Running => StudioTaskStatus::Running,
                        TaskStatusArg::Success => StudioTaskStatus::Success,
                        TaskStatusArg::Failed => StudioTaskStatus::Failed,
                        TaskStatusArg::Cancelled => StudioTaskStatus::Cancelled,
                    },
                    model_id: args.model_id.map(|m| m.trim().to_string()),
                    credits: args.credits,
                    progress: args.progress,
                };
                let reported = host.studio().report_studio(
                    args.project.trim(),
                    args.id.trim(),
                    args.claim.trim(),
                    &report,
                )?;
                let mut out = studio_value(hub, &reported.job);
                out["cancelled"] = json!(reported.cancelled);
                out["cancelTasks"] = json!(reported.cancel_tasks);
                if reported.cancelled {
                    out["note"] = json!(
                        "Cancelled in Maquette. Cancel each of cancelTasks with tripo_cancel_model_task, then stop; do not deliver."
                    );
                }
                Ok(out)
            })
            .await;
        respond(found)
    }

    #[tool(
        description = "Deliver the model of a Tripo Studio send you claimed: path is the absolute path of the .glb you downloaded from tripo_get_model_asset's model_url (a local file, never a URL, a link or a file inside the workspace's own folders; download to a folder such as Downloads). clips: Studio keeps each retargeted clip as a separate skeleton only .glb (the rigged model_url has no animation), so download each successful retarget's file the same way and pass [{ path, motion }]; Maquette adds them to the model by bone name. It checks each file is a GLB, unpacks meshopt compression, copies the model into the inbox as the asset's next version (a character is marked as one), settles the credits and ends your claim; the downloads stay where they are. Needs the model step to have succeeded, and the rig when the send asks for one. A clip of a motion the send does not list, a clip passed twice, or a clip path that cannot be read refuses the delivery; a clip file over 64 MB is refused alone (status refused, with its reason) while the model and the other clips still deliver. Answers the send with inboxFile, unpacked and clips: each clip the send asked for with status added, in-model, refused (with reason), not-delivered or not-retargeted. Then get_inbox_checks and accept_inbox_model (or the person) take it from the inbox."
    )]
    async fn deliver_studio_model(&self, Parameters(args): Parameters<DeliverStudioArgs>) -> Out {
        let found = self
            .blocking(move |host, hub| {
                let path = PathBuf::from(args.path.trim());
                if !path.is_absolute() {
                    return Err(ToolError::from(format!(
                        "{} is not an absolute path. Pass the full path of the .glb on this computer.",
                        args.path.trim()
                    )));
                }
                let clips = args
                    .clips
                    .iter()
                    .map(|clip| {
                        let file = PathBuf::from(clip.path.trim());
                        if file.is_absolute() {
                            Ok(StudioClip {
                                motion: clip.motion.trim().to_string(),
                                path: file,
                            })
                        } else {
                            Err(ToolError::from(format!(
                                "The clip {} is not an absolute path. Pass the full path of its .glb on this computer.",
                                clip.path.trim()
                            )))
                        }
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let delivered = host.studio().deliver_studio(
                    args.project.trim(),
                    args.id.trim(),
                    args.claim.trim(),
                    &path,
                    &clips,
                    args.credits,
                )?;
                let mut out = studio_value(hub, &delivered.job);
                out["inboxFile"] = json!(delivered.inbox_file);
                out["unpacked"] = json!(delivered.unpacked);
                out["clips"] = to_value(&delivered.clips);
                Ok(out)
            })
            .await;
        respond(found)
    }

    #[tool(
        description = "Fail a Tripo Studio send you claimed, with a reason a person can act on (never a signed URL, grant or object key: links and signed queries are removed, and it is cut at 600 characters): the send ends failed, the asset shows it, and the ledger keeps only what Studio tasks already cost (credits when you know them; nothing recorded when no task was reported, so report_studio_task every task you submitted before failing). Use it whenever a step fails and recovering by its idempotency key does not help. A person or an agent can retry it later with retry_provider_jobs, which waits for approval again."
    )]
    async fn fail_studio_job(&self, Parameters(args): Parameters<FailStudioArgs>) -> Out {
        let found = self
            .blocking(move |host, hub| {
                let job = host.studio().fail_studio(
                    args.project.trim(),
                    args.id.trim(),
                    args.claim.trim(),
                    &args.reason,
                    args.credits,
                )?;
                Ok(studio_value(hub, &job))
            })
            .await;
        respond(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_name_only_real_tools() {
        let tools = McpTools::tool_names();
        for rule in RULES {
            for word in rule.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                let ours = ["report_", "deliver_", "fail_", "claim_", "list_studio"];
                if ours.iter().any(|p| word.starts_with(p)) {
                    assert!(tools.iter().any(|t| t == word), "{word}");
                }
            }
        }
    }
}
