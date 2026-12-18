//! The exact Tripo Studio MCP calls a send needs, worked out from its
//! settings alone, so every agent passes the same arguments and the same
//! idempotency keys. The rules are Tripo's:
//!
//! - `pbr`, `texture_quality` and `delight` are left out without a texture;
//! - `generate_parts` is never sent (it needs `texture: false` and a
//!   granularity, and Maquette does not ask for parts);
//! - `geometry_quality` goes to HD v3.1 only, `symmetry` to Smart Mesh P2
//!   only, `quad` to HD and P2 (P1 makes triangles only);
//! - a face limit of 0 is left out (Studio then makes its maximum, so a
//!   send fills it in from the workspace budget before it gets here);
//! - multiview needs the front and at least one other view, else the front
//!   (or the first image) goes to image to model.
//!
//! What the agent fills in itself is named in `fill`: the upload object
//! keys of the views, and the model ids each step hands the next. Each
//! retarget says where its clip file comes from for the delivery.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value, json};

use super::keys::{Step, idempotency_key};
use super::settings::{
    StudioModel, StudioTopology, TripoStudioSettings, is_studio_motion, motion_name,
};
use crate::handoff::options::StudioMesh;

pub const IMAGE_TO_MODEL: &str = "tripo_image_to_model";
pub const MULTIVIEW_TO_MODEL: &str = "tripo_multiview_to_model";
pub const RIG_MODEL: &str = "tripo_rig_model";
pub const RETARGET_MODEL: &str = "tripo_retarget_model";
/// The views multiview takes besides the front.
const OTHER_VIEWS: [&str; 3] = ["left", "back", "right"];

/// One Studio MCP call.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioCall {
    /// The Studio MCP tool.
    pub tool: &'static str,
    pub idempotency_key: String,
    /// Its arguments, the key among them.
    pub args: Map<String, Value>,
    /// Arguments the agent adds itself.
    pub fill: Vec<&'static str>,
}

/// One ref image to upload, and where its object key goes.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioView {
    /// `front`, `left`, `back` or `right`.
    pub view: String,
    /// Absolute path on this computer.
    pub path: PathBuf,
    pub content_type: &'static str,
    /// The argument of the model call its upload object key goes in.
    pub arg: &'static str,
}

/// A motion to look up with `tripo_list_motion_presets` before retargeting
/// it, for a Maquette preset that is not a Studio motion id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionLookup {
    pub topology: StudioTopology,
    /// The preset's title to look for: `walk`.
    pub name: String,
}

/// Where a retargeted clip's file comes from. Studio keeps each clip as
/// its own skeleton only GLB: the rigged model's `model_url` has none.
pub const CLIP_FROM: &str = "Studio keeps this clip apart from the rigged model (whose model_url has no animation): once the task succeeds, download its retarget_result.download_url (tripo_get_model_task), or the animations[] entry of this motion in tripo_get_model_asset on the rigged model, to a local .glb, and pass it to deliver_studio_model in clips as { path, motion }.";

/// One clip to retarget onto the rigged model.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioRetarget {
    /// The motion as the send asked for it, which `report_studio_task`
    /// and `deliver_studio_model`'s clips take back as `motion`.
    pub motion: String,
    pub call: StudioCall,
    /// Set when `motion_id` must be looked up first.
    pub lookup: Option<MotionLookup>,
    /// Where the clip's file comes from for the delivery ([`CLIP_FROM`]).
    pub clip_from: &'static str,
}

/// Every call a Tripo Studio send makes, in order.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioPlan {
    pub views: Vec<StudioView>,
    pub model: StudioCall,
    pub rig: Option<StudioCall>,
    pub retarget: Vec<StudioRetarget>,
}

fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => "image/png",
    }
}

/// The views that go to the model call: front plus the others for
/// multiview, else one image for image to model.
fn pick_views(images: &[PathBuf], views: &[String]) -> (bool, Vec<StudioView>) {
    let named = |n: usize| views.get(n).map(String::as_str);
    let front = (0..images.len()).find(|&n| named(n) == Some("front"));
    let mut others: Vec<StudioView> = Vec::new();
    for (n, path) in images.iter().enumerate() {
        let Some(view) = named(n).and_then(|v| OTHER_VIEWS.iter().find(|o| **o == v)) else {
            continue;
        };
        if others.iter().all(|o| o.arg != *view) {
            others.push(StudioView {
                view: (*view).to_string(),
                path: path.clone(),
                content_type: content_type(path),
                arg: view,
            });
        }
    }
    match front {
        Some(front) if !others.is_empty() => {
            let path = &images[front];
            let mut picked = vec![StudioView {
                view: "front".to_string(),
                path: path.clone(),
                content_type: content_type(path),
                arg: "front",
            }];
            picked.extend(others);
            (true, picked)
        }
        _ => {
            let n = front.unwrap_or(0);
            let picked = images
                .get(n)
                .map(|path| StudioView {
                    view: named(n).unwrap_or("front").to_string(),
                    path: path.clone(),
                    content_type: content_type(path),
                    arg: "image_key",
                })
                .into_iter()
                .collect();
            (false, picked)
        }
    }
}

/// The model call's arguments, by Tripo's rules.
pub fn model_args(settings: &TripoStudioSettings, key: &str) -> Map<String, Value> {
    let model = settings.model;
    let mut args = Map::new();
    args.insert("idempotency_key".into(), json!(key));
    args.insert(
        "family".into(),
        json!(match model.mesh() {
            StudioMesh::HdModel => "hd",
            StudioMesh::SmartMesh => "smart_mesh",
        }),
    );
    args.insert("model_version".into(), json!(model.id()));
    args.insert("texture".into(), json!(settings.texture));
    if settings.texture {
        args.insert("texture_quality".into(), json!(settings.texture_quality));
        args.insert("pbr".into(), json!(settings.pbr));
        args.insert("delight".into(), json!(settings.delight));
    }
    if model == StudioModel::HdV31 {
        args.insert("geometry_quality".into(), json!(settings.geometry_quality));
    }
    if model != StudioModel::SmartMeshP1 {
        args.insert("quad".into(), json!(settings.quad));
    }
    if model == StudioModel::SmartMeshP2 {
        args.insert("symmetry".into(), json!(settings.symmetry));
    }
    if settings.face_limit > 0 {
        args.insert("face_limit".into(), json!(settings.face_limit));
    }
    args
}

/// Every call of the job `job` in `project` (whose keys `nonce` makes
/// unique to this send), with its images (absolute, front first) and their
/// views.
pub fn plan(
    project: &str,
    job: &str,
    nonce: &str,
    settings: &TripoStudioSettings,
    images: &[PathBuf],
    views: &[String],
) -> StudioPlan {
    let (multi, views) = pick_views(images, views);
    let key = idempotency_key(project, job, nonce, Step::Model);
    let model = StudioCall {
        tool: if multi {
            MULTIVIEW_TO_MODEL
        } else {
            IMAGE_TO_MODEL
        },
        args: model_args(settings, &key),
        idempotency_key: key,
        fill: views.iter().map(|v| v.arg).collect(),
    };
    let rig = settings.rig.as_ref().map(|rig| {
        let key = idempotency_key(project, job, nonce, Step::Rig);
        let mut args = Map::new();
        args.insert("idempotency_key".into(), json!(key));
        args.insert("topology".into(), json!(rig.topology));
        args.insert("spec".into(), json!(rig.spec));
        StudioCall {
            tool: RIG_MODEL,
            idempotency_key: key,
            args,
            fill: vec!["source_model_id"],
        }
    });
    let retarget = settings
        .rig
        .iter()
        .flat_map(|rig| rig.animations.iter().map(move |m| (rig.topology, m)))
        .map(|(topology, motion)| {
            let key = idempotency_key(project, job, nonce, Step::Retarget(motion_name(motion)));
            let mut args = Map::new();
            args.insert("idempotency_key".into(), json!(key));
            args.insert("motion_source".into(), json!("preset"));
            let studio = is_studio_motion(motion);
            if studio {
                args.insert("motion_id".into(), json!(motion));
            }
            StudioRetarget {
                motion: motion.clone(),
                call: StudioCall {
                    tool: RETARGET_MODEL,
                    idempotency_key: key,
                    args,
                    fill: if studio {
                        vec!["source_model_id"]
                    } else {
                        vec!["source_model_id", "motion_id"]
                    },
                },
                lookup: (!studio).then(|| MotionLookup {
                    topology,
                    name: motion_name(motion).to_string(),
                }),
                clip_from: CLIP_FROM,
            }
        })
        .collect();
    StudioPlan {
        views,
        model,
        rig,
        retarget,
    }
}

#[cfg(test)]
mod tests;
