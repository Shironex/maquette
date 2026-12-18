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
use maquette_glb::add_clips::{ClipAdded, ClipFile, MAX_CLIP_BYTES, add_clips, animation_names};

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

/// What reading a clip file gave: its bytes, or the reason to refuse that
/// clip alone (it is over the size a clip may be).
pub(super) type ClipRead = Result<Vec<u8>, String>;

/// Reads every clip file with the same rules as the model (`read`, which
/// answers `None` for a file over the clip size), so a wrong path stops the
/// delivery before anything lands while an oversized file refuses only its
/// own clip.
pub(super) fn read_clips(
    workspace: &Workspace,
    clips: &[StudioClip],
    read: impl Fn(&Workspace, &Path) -> CoreResult<Option<Vec<u8>>>,
) -> CoreResult<Vec<ClipRead>> {
    clips
        .iter()
        .map(|clip| {
            Ok(read(workspace, &clip.path)?.ok_or_else(|| {
                format!(
                    "it is over {} MB, more than a skeleton only clip needs",
                    MAX_CLIP_BYTES >> 20
                )
            }))
        })
        .collect()
}

/// `model` with the clip files (`motions[n]` read into `files[n]`) added,
/// and what became of every clip `settings` asks for, `steps` telling a
/// clip that never retargeted from one that was not delivered.
pub(super) fn merge(
    model: Vec<u8>,
    motions: &[String],
    files: &[ClipRead],
    settings: &TripoStudioSettings,
    steps: &[StudioStep],
) -> (Vec<u8>, Vec<ClipOutcome>) {
    let names: Vec<&str> = motions.iter().map(|m| motion_name(m)).collect();
    // The clips that were read, with where each stands among `motions`.
    let (at, wanted): (Vec<usize>, Vec<ClipFile<'_>>) = names
        .iter()
        .zip(files)
        .enumerate()
        .filter_map(|(n, (name, read))| {
            let bytes = read.as_deref().ok()?;
            Some((n, ClipFile { name, bytes }))
        })
        .unzip();
    let mut added: Vec<Option<ClipAdded>> = files
        .iter()
        .map(|read| {
            read.as_ref()
                .err()
                .map(|why| ClipAdded::Refused(why.clone()))
        })
        .collect();
    let (bytes, present) = if wanted.is_empty() {
        (model, None)
    } else {
        match add_clips(&model, &wanted) {
            Ok(merged) => {
                for (n, result) in at.iter().zip(merged.clips) {
                    added[*n] = Some(result);
                }
                (merged.bytes, Some(merged.animations))
            }
            Err(err) => {
                for n in &at {
                    added[*n] = Some(ClipAdded::Refused(err.to_string()));
                }
                (model, None)
            }
        }
    };
    let present = present.unwrap_or_else(|| animation_names(&bytes));
    let outcomes = settings
        .animations()
        .iter()
        .map(|motion| {
            let name = motion_name(motion).to_string();
            let delivered = motions.iter().position(|m| m == motion);
            let (status, reason) = match delivered
                .and_then(|n| added.get(n))
                .and_then(Option::as_ref)
            {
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
