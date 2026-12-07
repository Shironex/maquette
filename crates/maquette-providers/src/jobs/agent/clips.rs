//! The clips of a Tripo Studio delivery. Studio keeps each retargeted
//! motion as its own skeleton only GLB (one skin, one animation, no mesh)
//! beside the rigged model, whose own download has no animation. The agent
//! downloads each clip and passes it with the model; the clips are added
//! to the model by bone name (`maquette_glb::add_clips`), and the answer
//! says, for every clip the send asked for, whether it arrived.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::steps::motion_of;
use crate::error::{CoreError, CoreResult};
use crate::jobs::Workspace;
use crate::studio::settings::motion_name;
use crate::studio::{StudioStep, StudioStepKind, StudioTaskStatus, TripoStudioSettings};
use maquette_glb::add_clips::{ClipAdded, ClipFile, add_clips, animation_names};

/// A clip file the agent delivers with the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioClip {
    /// The motion as the plan's retarget entry names it (`preset:walk`), or
    /// its short name (`walk`).
    pub motion: String,
    /// The downloaded skeleton only `.glb`, on this computer.
    pub path: PathBuf,
}

/// Whether a clip the send asked for arrived with the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClipStatus {
    /// Delivered as a clip file and added to the model.
    Added,
    /// The model came with it already (an export with the clips baked in).
    InModel,
    /// Delivered, but it could not be added; `reason` says why.
    Refused,
    /// Retargeted in Studio, but no clip file came with the model.
    NotDelivered,
    /// No retarget task of it succeeded.
    NotRetargeted,
}

/// One clip the send asked for, and what became of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipOutcome {
    /// The motion as the send lists it.
    pub motion: String,
    /// Its name in the model: `walk`.
    pub name: String,
    pub status: ClipStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Checks the clips against the send: each a motion it asked for, once.
/// Answers each clip's motion as the send lists it.
pub(super) fn check_clips(
    settings: &TripoStudioSettings,
    clips: &[StudioClip],
) -> CoreResult<Vec<String>> {
    if !clips.is_empty() && settings.animations().is_empty() {
        return Err(CoreError::Invalid(
            "This send retargets no clips, so it takes no clip files.".to_string(),
        ));
    }
    let mut seen = HashSet::new();
    clips
        .iter()
        .map(|clip| {
            let motion = motion_of(settings, Some(&clip.motion))?;
            if !seen.insert(motion.clone()) {
                return Err(CoreError::Invalid(format!(
                    "The clip {} is passed twice.",
                    motion_name(&motion)
                )));
            }
            Ok(motion)
        })
        .collect()
}

/// Reads every clip file with the same rules as the model (`read`), so a
/// wrong path stops the delivery before anything lands.
pub(super) fn read_clips(
    workspace: &Workspace,
    clips: &[StudioClip],
    read: impl Fn(&Workspace, &Path) -> CoreResult<Vec<u8>>,
) -> CoreResult<Vec<Vec<u8>>> {
    clips
        .iter()
        .map(|clip| read(workspace, &clip.path))
        .collect()
}

/// `model` with the clip files (`motions[n]` read into `files[n]`) added,
/// and what became of every clip `settings` asks for, `steps` telling a
/// clip that never retargeted from one that was not delivered.
pub(super) fn merge(
    model: Vec<u8>,
    motions: &[String],
    files: &[Vec<u8>],
    settings: &TripoStudioSettings,
    steps: &[StudioStep],
) -> (Vec<u8>, Vec<ClipOutcome>) {
    let names: Vec<&str> = motions.iter().map(|m| motion_name(m)).collect();
    let wanted: Vec<ClipFile<'_>> = names
        .iter()
        .zip(files)
        .map(|(name, bytes)| ClipFile {
            name,
            bytes: bytes.as_slice(),
        })
        .collect();
    let (bytes, added, present) = if wanted.is_empty() {
        let present = animation_names(&model);
        (model, Vec::new(), present)
    } else {
        match add_clips(&model, &wanted) {
            Ok(merged) => (merged.bytes, merged.clips, merged.animations),
            Err(err) => {
                let present = animation_names(&model);
                let refused = vec![ClipAdded::Refused(err.to_string()); wanted.len()];
                (model, refused, present)
            }
        }
    };
    let outcomes = settings
        .animations()
        .iter()
        .map(|motion| {
            let name = motion_name(motion).to_string();
            let delivered = motions.iter().position(|m| m == motion);
            let (status, reason) = match delivered.and_then(|n| added.get(n)) {
                Some(ClipAdded::Added { .. }) => (ClipStatus::Added, None),
                Some(ClipAdded::AlreadyThere) => (ClipStatus::InModel, None),
                Some(ClipAdded::Refused(reason)) => (ClipStatus::Refused, Some(reason.clone())),
                None if present.iter().any(|a| a.eq_ignore_ascii_case(&name)) => {
                    (ClipStatus::InModel, None)
                }
                None if retargeted(steps, motion) => (ClipStatus::NotDelivered, None),
                None => (ClipStatus::NotRetargeted, None),
            };
            ClipOutcome {
                motion: motion.clone(),
                name,
                status,
                reason,
            }
        })
        .collect();
    (bytes, outcomes)
}

fn retargeted(steps: &[StudioStep], motion: &str) -> bool {
    steps.iter().any(|step| {
        step.kind == StudioStepKind::Retarget
            && step.motion.as_deref() == Some(motion)
            && step.status == StudioTaskStatus::Success
    })
}

/// The clips in words for the send's message: ". With the clips idle.
/// Without the clips walk (retargeted but not delivered)". Empty when the
/// send asked for none.
pub(super) fn clips_line(outcomes: &[ClipOutcome]) -> String {
    let arrived: Vec<&str> = outcomes
        .iter()
        .filter(|o| matches!(o.status, ClipStatus::Added | ClipStatus::InModel))
        .map(|o| o.name.as_str())
        .collect();
    let missing: Vec<String> = outcomes
        .iter()
        .filter_map(|o| {
            let why = match o.status {
                ClipStatus::Added | ClipStatus::InModel => return None,
                ClipStatus::NotDelivered => "retargeted but not delivered".to_string(),
                ClipStatus::NotRetargeted => "not retargeted".to_string(),
                ClipStatus::Refused => format!(
                    "could not be added: {}",
                    o.reason.as_deref().unwrap_or("unknown")
                ),
            };
            Some(format!("{} ({why})", o.name))
        })
        .collect();
    let mut line = String::new();
    if !arrived.is_empty() {
        line.push_str(&format!(". With the clips {}", arrived.join(", ")));
    }
    if !missing.is_empty() {
        line.push_str(&format!(". Without the clips {}", missing.join(", ")));
    }
    line
}
