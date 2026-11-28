//! The checks a send's inputs pass before anything is saved: each image is
//! a picture inside the project, small enough for the providers, and a
//! texture prompt only goes to Meshy.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{CoreError, CoreResult};
use crate::meshy;
use crate::presets::ProviderId;
use maquette_model::workspace::is_single_segment;

pub(super) fn check_image(project_dir: &Path, rel: &str) -> CoreResult<PathBuf> {
    let clean = rel.replace('\\', "/");
    let ok = !clean.starts_with('/')
        && !clean.contains(':')
        && clean
            .split('/')
            .all(|part| is_single_segment(part) || part.is_empty());
    if !ok || clean.split('/').any(|p| p.is_empty()) {
        return Err(CoreError::Invalid(format!(
            "{rel} is not an image in this project."
        )));
    }
    let path = project_dir.join(&clean);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !["png", "jpg", "jpeg", "webp"].contains(&ext.as_str()) {
        return Err(CoreError::Invalid(format!(
            "{rel} is not a PNG, JPEG or WebP image."
        )));
    }
    let meta = fs::metadata(&path).map_err(|e| CoreError::io(&path, e))?;
    if meta.len() > meshy::MAX_IMAGE_BYTES {
        return Err(CoreError::Invalid(format!(
            "{rel} is over 20 MB, the most Tripo and Meshy take."
        )));
    }
    Ok(path)
}

/// The most characters Meshy takes in a texture prompt.
const MAX_PROMPT: usize = 800;

/// A trimmed prompt, `None` when blank. Only Meshy takes one.
pub(super) fn check_prompt(
    service: ProviderId,
    prompt: Option<&str>,
) -> CoreResult<Option<String>> {
    let Some(text) = prompt.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    if service != ProviderId::Meshy {
        return Err(CoreError::Invalid(
            "Only Meshy takes a texture prompt; Tripo makes the model from the images alone."
                .to_string(),
        ));
    }
    if text.chars().count() > MAX_PROMPT {
        return Err(CoreError::Invalid(format!(
            "Keep the texture prompt to {MAX_PROMPT} characters; Meshy refuses longer ones."
        )));
    }
    Ok(Some(text.to_string()))
}
