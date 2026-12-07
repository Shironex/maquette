//! Adds clips kept in skeleton only GLBs to a rigged model, without
//! Blender. A generator that retargets a motion onto a model it rigged may
//! hand each clip back as its own file (the same skeleton, no mesh, one
//! animation) beside a rigged model with none. The clip's keys are already
//! made for this skeleton, so they are copied as they are: each channel
//! goes to the model's node with the same name, its key times and values
//! copied into the model's binary chunk. Nothing is retargeted or resampled.
//!
//! A clip file may be meshopt compressed; it is unpacked first. A clip
//! whose bones do not match the model is refused with a reason, and the
//! model keeps the clips that did match.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::meshopt;
use crate::vrm::container::{append_view, invalid, join, push, split};
use maquette_base::error::CoreResult;

/// One clip file to add.
#[derive(Debug, Clone, Copy)]
pub struct ClipFile<'a> {
    /// The name the clip gets in the model, such as `walk`.
    pub name: &'a str,
    /// The clip's GLB bytes, plain or meshopt compressed.
    pub bytes: &'a [u8],
}

/// What happened to one clip file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipAdded {
    /// Added, with how many of its channels found no node in the model
    /// and were left out.
    Added { channels: usize, skipped: usize },
    /// The model has an animation of this name already, so it was left.
    AlreadyThere,
    /// Not added, and why, in a sentence.
    Refused(String),
}

/// The model with the clips added.
#[derive(Debug, Clone)]
pub struct Merged {
    pub bytes: Vec<u8>,
    /// One per clip file, in order.
    pub clips: Vec<ClipAdded>,
    /// The model's animation names afterwards.
    pub animations: Vec<String>,
}

/// The animation names of a GLB; none when it does not read.
pub fn animation_names(glb: &[u8]) -> Vec<String> {
    split(glb).map(|(json, _)| names(&json)).unwrap_or_default()
}

fn names(json: &Value) -> Vec<String> {
    json.get("animations")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|a| a.get("name").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Adds each clip of `clips` to `model` (see the module docs). Refused as a
/// whole only when the model itself cannot take anything (not a GLB, or
/// its binary data kept outside the file).
pub fn add_clips(model: &[u8], clips: &[ClipFile<'_>]) -> CoreResult<Merged> {
    let (mut json, mut bin) =
        split(model).map_err(|_| invalid("The model is not a well formed .glb."))?;
    let targets = NodeNames::of(&json);
    let mut outcomes = Vec::with_capacity(clips.len());
    for clip in clips {
        let taken = names(&json);
        let outcome = if taken.iter().any(|n| n.eq_ignore_ascii_case(clip.name)) {
            ClipAdded::AlreadyThere
        } else {
            match add_one(&mut json, &mut bin, &targets, clip) {
                Ok(added) => added,
                Err(reason) => ClipAdded::Refused(reason),
            }
        };
        outcomes.push(outcome);
    }
    let animations = names(&json);
    Ok(Merged {
        bytes: join(&json, bin)?,
        clips: outcomes,
        animations,
    })
}

/// The model's nodes by name, for the clips' channels to find.
struct NodeNames {
    exact: HashMap<String, Option<usize>>,
    bare: HashMap<String, Option<usize>>,
}

/// A bone name without a rig's prefix: `Hips` for `mixamorig:Hips`.
fn bare(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).to_lowercase()
}

impl NodeNames {
    fn of(json: &Value) -> Self {
        let mut exact: HashMap<String, Option<usize>> = HashMap::new();
        let mut bare_names: HashMap<String, Option<usize>> = HashMap::new();
        let nodes = json.get("nodes").and_then(Value::as_array);
        for (i, node) in nodes.into_iter().flatten().enumerate() {
            let Some(name) = node.get("name").and_then(Value::as_str) else {
                continue;
            };
            // A name two nodes share points nowhere.
            exact
                .entry(name.to_string())
                .and_modify(|e| *e = None)
                .or_insert(Some(i));
            bare_names
                .entry(bare(name))
                .and_modify(|e| *e = None)
                .or_insert(Some(i));
        }
        Self {
            exact,
            bare: bare_names,
        }
    }

    fn find(&self, name: &str) -> Option<usize> {
        match self.exact.get(name) {
            Some(found) => *found,
            None => self.bare.get(&bare(name)).copied().flatten(),
        }
    }
}

/// Adds the first animation of one clip file; `Err` says why it was not.
fn add_one(
    json: &mut Value,
    bin: &mut Vec<u8>,
    targets: &NodeNames,
    clip: &ClipFile<'_>,
) -> Result<ClipAdded, String> {
    if !clip.bytes.starts_with(b"glTF") {
        return Err("it is not a well formed .glb".to_string());
    }
    let plain = match meshopt::unpack_glb(clip.bytes) {
        Ok(Some(plain)) => plain,
        Ok(None) => clip.bytes.to_vec(),
        Err(err) => return Err(format!("its compression could not be unpacked ({err})")),
    };
    let (cjson, cbin) = split(&plain).map_err(|_| "it is not a well formed .glb".to_string())?;
    let animation = cjson
        .get("animations")
        .and_then(Value::as_array)
        .and_then(|list| list.first())
        .ok_or_else(|| "it holds no animation".to_string())?;
    let channels = animation
        .get("channels")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let samplers = animation
        .get("samplers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let node_name = |n: u64| -> Option<&str> {
        cjson
            .get("nodes")?
            .get(usize::try_from(n).ok()?)?
            .get("name")?
            .as_str()
    };
    // Each kept channel: its sampler in the clip and its node in the model.
    let mut kept: Vec<(usize, usize, String)> = Vec::new();
    let mut counted = 0usize;
    for channel in &channels {
        let target = channel.get("target");
        let path = target
            .and_then(|t| t.get("path"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        // Morph weights belong to a mesh, which a skeleton only clip has not.
        if !matches!(path, "translation" | "rotation" | "scale") {
            continue;
        }
        counted += 1;
        let node = target
            .and_then(|t| t.get("node"))
            .and_then(Value::as_u64)
            .and_then(node_name)
            .and_then(|name| targets.find(name));
        let sampler = channel
            .get("sampler")
            .and_then(Value::as_u64)
            .and_then(|s| usize::try_from(s).ok())
            .filter(|s| *s < samplers.len());
        if let (Some(node), Some(sampler)) = (node, sampler) {
            kept.push((sampler, node, path.to_string()));
        }
    }
    if counted == 0 {
        return Err("its animation moves no bones".to_string());
    }
    if kept.is_empty() {
        return Err("none of its bones are in the model".to_string());
    }
    // Fewer than half its keys on the model's bones: not the same skeleton.
    if kept.len() * 2 < counted {
        return Err(format!(
            "only {} of its {counted} bone keys match the model's bones",
            kept.len()
        ));
    }
    // Copy each sampler once, and each accessor once (samplers share times).
    let mut copied: HashMap<usize, usize> = HashMap::new();
    let mut new_samplers: Vec<Value> = Vec::new();
    let mut sampler_at: HashMap<usize, usize> = HashMap::new();
    let used: HashSet<usize> = kept.iter().map(|(s, _, _)| *s).collect();
    let mut order: Vec<usize> = used.into_iter().collect();
    order.sort_unstable();
    for s in order {
        let sampler = &samplers[s];
        let mut copy_accessor = |key: &str| -> Result<usize, String> {
            let index = sampler
                .get(key)
                .and_then(Value::as_u64)
                .and_then(|i| usize::try_from(i).ok())
                .ok_or_else(|| format!("a key sampler has no {key}"))?;
            if let Some(done) = copied.get(&index) {
                return Ok(*done);
            }
            let (accessor, bytes) = read_accessor(&cjson, &cbin, index)?;
            let view = append_view(json, bin, &bytes).map_err(|e| e.to_string())?;
            let mut accessor = accessor;
            accessor["bufferView"] = json!(view);
            let at = push(json, "accessors", accessor);
            copied.insert(index, at);
            Ok(at)
        };
        let input = copy_accessor("input")?;
        let output = copy_accessor("output")?;
        let interpolation = sampler
            .get("interpolation")
            .cloned()
            .unwrap_or_else(|| json!("LINEAR"));
        sampler_at.insert(s, new_samplers.len());
        new_samplers
            .push(json!({ "input": input, "output": output, "interpolation": interpolation }));
    }
    let new_channels: Vec<Value> = kept
        .iter()
        .filter_map(|(s, node, path)| {
            let sampler = sampler_at.get(s)?;
            Some(json!({ "sampler": sampler, "target": { "node": node, "path": path } }))
        })
        .collect();
    push(
        json,
        "animations",
        json!({ "name": clip.name, "samplers": new_samplers, "channels": new_channels }),
    );
    Ok(ClipAdded::Added {
        channels: kept.len(),
        skipped: counted - kept.len(),
    })
}

/// Bytes per component of a glTF component type.
fn component_size(kind: u64) -> Option<usize> {
    match kind {
        5120 | 5121 => Some(1),
        5122 | 5123 => Some(2),
        5125 | 5126 => Some(4),
        _ => None,
    }
}

/// Components per element of a glTF accessor type.
fn width(kind: &str) -> Option<usize> {
    match kind {
        "SCALAR" => Some(1),
        "VEC2" => Some(2),
        "VEC3" => Some(3),
        "VEC4" | "MAT2" => Some(4),
        "MAT3" => Some(9),
        "MAT4" => Some(16),
        _ => None,
    }
}

/// An accessor of the clip with its elements packed tight, and the
/// accessor's JSON without its view or offset, ready to point at a new view.
fn read_accessor(json: &Value, bin: &[u8], index: usize) -> Result<(Value, Vec<u8>), String> {
    let bad = || format!("its key data (accessor {index}) is not well formed");
    let accessor = json
        .get("accessors")
        .and_then(|a| a.get(index))
        .ok_or_else(bad)?;
    if accessor.get("sparse").is_some() {
        return Err(format!("its key data (accessor {index}) is sparse"));
    }
    let count = accessor
        .get("count")
        .and_then(Value::as_u64)
        .and_then(|c| usize::try_from(c).ok())
        .ok_or_else(bad)?;
    let element = accessor
        .get("componentType")
        .and_then(Value::as_u64)
        .and_then(component_size)
        .zip(accessor.get("type").and_then(Value::as_str).and_then(width))
        .map(|(size, n)| size * n)
        .ok_or_else(bad)?;
    let view_index = accessor
        .get("bufferView")
        .and_then(Value::as_u64)
        .ok_or_else(bad)?;
    let view = json
        .get("bufferViews")
        .and_then(|v| v.get(usize::try_from(view_index).ok()?))
        .ok_or_else(bad)?;
    if view.get("buffer").and_then(Value::as_u64).unwrap_or(0) != 0 {
        return Err(format!(
            "its key data (accessor {index}) is outside the file"
        ));
    }
    let get = |v: &Value, key: &str| -> usize {
        v.get(key)
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0)
    };
    let stride = match get(view, "byteStride") {
        0 => element,
        s => s,
    };
    let start = get(view, "byteOffset")
        .checked_add(get(accessor, "byteOffset"))
        .ok_or_else(bad)?;
    let view_end = get(view, "byteOffset")
        .checked_add(get(view, "byteLength"))
        .ok_or_else(bad)?;
    let mut bytes = Vec::with_capacity(count.saturating_mul(element));
    for n in 0..count {
        let at = n
            .checked_mul(stride)
            .and_then(|o| o.checked_add(start))
            .ok_or_else(bad)?;
        let end = at.checked_add(element).ok_or_else(bad)?;
        if end > view_end {
            return Err(bad());
        }
        bytes.extend_from_slice(bin.get(at..end).ok_or_else(bad)?);
    }
    let mut out = accessor.clone();
    if let Some(map) = out.as_object_mut() {
        map.remove("byteOffset");
        map.remove("name");
    }
    Ok((out, bytes))
}

#[cfg(test)]
mod tests;
