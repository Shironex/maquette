//! What a Tripo Studio send asks for: the model on the Tripo Studio MCP,
//! its mesh and texture settings, and the rig with the clips to retarget.
//! The values are the MCP's own (model ids, `standard`/`detailed`/`extreme`,
//! rig topologies and specs), so the arguments an agent passes are these
//! settings read out field by field (see [`super::args`]).

use serde::{Deserialize, Serialize};

use crate::catalog::is_tripo_p_series;
use crate::handoff::options::StudioMesh;
use crate::presets::{
    PresetVariant, TripoGeometryQuality, TripoPreset, TripoRigSpec, TripoTextureQuality,
};

/// The lowest face limit the Studio MCP takes.
pub const STUDIO_MIN_FACES: u32 = 500;
/// The triangles per model a send aims at when the workspace has no
/// budget set: the workspace's own default.
const DEFAULT_BUDGET: u32 = 60_000;
/// Clips one send retargets at most, one task each.
pub const STUDIO_MAX_ANIMATIONS: usize = 5;
/// The longest motion id the Studio MCP takes.
const MAX_MOTION_ID: usize = 128;

/// A model on the Tripo Studio MCP. The value is the MCP's `model_version`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub enum StudioModel {
    #[serde(rename = "v2.5-20250123")]
    HdV25,
    #[serde(rename = "v3.0-20250812")]
    HdV30,
    #[serde(rename = "v3.1-20260211")]
    HdV31,
    /// Smart Mesh P1: triangles only, at most 20,000 faces.
    #[serde(rename = "Nexus-v1.0-20260214")]
    SmartMeshP1,
    /// Smart Mesh P2: quads or triangles, and the only one with symmetry.
    #[serde(rename = "Nexus-v2.0-20260801")]
    SmartMeshP2,
}

impl StudioModel {
    pub const ALL: [StudioModel; 5] = [
        StudioModel::HdV31,
        StudioModel::HdV30,
        StudioModel::HdV25,
        StudioModel::SmartMeshP2,
        StudioModel::SmartMeshP1,
    ];

    /// The MCP's `model_version`.
    pub fn id(self) -> &'static str {
        match self {
            Self::HdV25 => "v2.5-20250123",
            Self::HdV30 => "v3.0-20250812",
            Self::HdV31 => "v3.1-20260211",
            Self::SmartMeshP1 => "Nexus-v1.0-20260214",
            Self::SmartMeshP2 => "Nexus-v2.0-20260801",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::HdV25 => "HD v2.5",
            Self::HdV30 => "HD v3.0",
            Self::HdV31 => "HD v3.1",
            Self::SmartMeshP1 => "Smart Mesh P1",
            Self::SmartMeshP2 => "Smart Mesh P2",
        }
    }

    /// One line on when to pick it.
    pub fn note(self) -> &'static str {
        match self {
            Self::HdV31 => "Latest high detail model",
            Self::HdV30 => "Previous stable version",
            Self::HdV25 => "Legacy, for older projects",
            Self::SmartMeshP2 => "Game ready, quads or triangles, symmetry",
            Self::SmartMeshP1 => "Low poly, triangles, up to 20,000 faces",
        }
    }

    /// The MCP's `family`: HD Model or Smart Mesh.
    pub fn mesh(self) -> StudioMesh {
        match self {
            Self::HdV25 | Self::HdV30 | Self::HdV31 => StudioMesh::HdModel,
            Self::SmartMeshP1 | Self::SmartMeshP2 => StudioMesh::SmartMesh,
        }
    }

    /// The Studio model closest to a Tripo API model id.
    pub fn from_api(model: &str) -> Self {
        let model = model.trim();
        if model.starts_with("P1") || model.starts_with("p1") {
            Self::SmartMeshP1
        } else if is_tripo_p_series(model) {
            Self::SmartMeshP2
        } else if model.starts_with("v2") {
            Self::HdV25
        } else if model.starts_with("v3.0") {
            Self::HdV30
        } else {
            Self::HdV31
        }
    }

    /// The highest face limit the MCP takes for this model.
    pub fn max_faces(self, quad: bool, geometry: TripoGeometryQuality) -> u32 {
        match (self, quad) {
            (Self::SmartMeshP1, _) => 20_000,
            (Self::SmartMeshP2, true) => 25_000,
            (Self::SmartMeshP2, false) => 50_000,
            (_, true) => 50_000,
            (Self::HdV31, false) if geometry == TripoGeometryQuality::Detailed => 2_000_000,
            (_, false) => 1_000_000,
        }
    }
}

/// The skeleton shape `tripo_rig_model` fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum StudioTopology {
    Biped,
    Quadruped,
    Hexapod,
    Octopod,
    Avian,
    Serpentine,
    Aquatic,
    Others,
}

/// The bone naming `tripo_rig_model` uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum StudioRigSpec {
    Tripo,
    Mixamo,
    ActorCore,
    Unity,
    Unreal,
    Vrm,
}

impl From<TripoRigSpec> for StudioRigSpec {
    fn from(spec: TripoRigSpec) -> Self {
        match spec {
            TripoRigSpec::Mixamo => Self::Mixamo,
            TripoRigSpec::Tripo => Self::Tripo,
            TripoRigSpec::Vrm => Self::Vrm,
        }
    }
}

/// The rig a Tripo Studio send adds once the model is made, and the clips
/// it retargets onto it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StudioRigging {
    pub topology: StudioTopology,
    pub spec: StudioRigSpec,
    /// Motions to retarget, one task each: a Studio motion id
    /// (`preset:biped:walk`) or a Maquette preset (`preset:walk`), which the
    /// agent looks up by name with `tripo_list_motion_presets`. At most 5.
    #[serde(default)]
    pub animations: Vec<String>,
}

/// What a Tripo Studio send asks the Studio MCP for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TripoStudioSettings {
    pub model: StudioModel,
    /// Detailed geometry: HD v3.1 only.
    pub geometry_quality: TripoGeometryQuality,
    /// Quad topology: HD and Smart Mesh P2. P1 makes triangles only.
    pub quad: bool,
    /// Smart Mesh P2 only.
    pub symmetry: bool,
    /// The face limit asked for. 0 (adaptive) is filled in from the
    /// workspace's triangles per model when the send is made (see
    /// [`TripoStudioSettings::with_budget`]): Studio's own default is its
    /// maximum, a million triangles on HD.
    pub face_limit: u32,
    pub texture: bool,
    /// 2K, 4K or 8K; only with a texture.
    pub texture_quality: TripoTextureQuality,
    /// PBR maps; only with a texture.
    pub pbr: bool,
    /// Remove the lighting baked into the texture; only with a texture.
    pub delight: bool,
    /// The rig and its clips; `None` makes no rig.
    pub rig: Option<StudioRigging>,
}

impl TripoStudioSettings {
    /// What the Tripo preset of `variant` says, in Studio terms: its model,
    /// texture and face limit (adaptive, 0, when Studio would refuse it),
    /// remove lighting on with a texture, triangles, and the preset's rig
    /// and clips for a character.
    pub fn from_preset(preset: &TripoPreset, variant: PresetVariant) -> Self {
        let model = StudioModel::from_api(&preset.model);
        let geometry_quality = if model == StudioModel::HdV31 {
            preset.geometry_quality
        } else {
            TripoGeometryQuality::Standard
        };
        let face_limit = preset.face_limit;
        let fits =
            (STUDIO_MIN_FACES..=model.max_faces(false, geometry_quality)).contains(&face_limit);
        let rig = (variant == PresetVariant::Character && preset.rig).then(|| StudioRigging {
            topology: StudioTopology::Biped,
            spec: preset.rig_spec.into(),
            animations: preset
                .animations
                .iter()
                .take(STUDIO_MAX_ANIMATIONS)
                .cloned()
                .collect(),
        });
        Self {
            model,
            geometry_quality,
            quad: false,
            symmetry: false,
            face_limit: if fits { face_limit } else { 0 },
            texture: preset.texture,
            texture_quality: preset.texture_quality,
            pbr: preset.texture && preset.pbr,
            delight: preset.texture,
            rig,
        }
    }

    /// The clips it retargets, none without a rig.
    pub fn animations(&self) -> &[String] {
        self.rig.as_ref().map_or(&[], |r| r.animations.as_slice())
    }

    /// The face limit an adaptive (0) send asks for, from `budget`, the
    /// workspace's triangles per model (the inbox check's budget): the
    /// budget in triangles, half of it in quads (a quad is two triangles),
    /// within the range Studio takes for the model.
    pub fn budget_faces(&self, budget: u32) -> u32 {
        let budget = if budget == 0 { DEFAULT_BUDGET } else { budget };
        let faces = if self.quad { budget / 2 } else { budget };
        faces.clamp(
            STUDIO_MIN_FACES,
            self.model.max_faces(self.quad, self.geometry_quality),
        )
    }

    /// These settings with an adaptive (0) face limit filled in from
    /// `budget` (see [`Self::budget_faces`]); a face limit already set
    /// stays. Studio has no adaptive: left out, it makes its maximum.
    #[must_use]
    pub fn with_budget(mut self, budget: u32) -> Self {
        if self.face_limit == 0 {
            self.face_limit = self.budget_faces(budget);
        }
        self
    }
}

/// The short name of a motion, for its key and its label: `walk` for
/// `preset:walk` and `preset:biped:walk`.
pub fn motion_name(motion: &str) -> &str {
    motion.rsplit(':').next().unwrap_or(motion)
}

/// True for a Studio motion id the agent can pass as it is
/// (`preset:biped:walk`), false for a Maquette preset it looks up.
pub fn is_studio_motion(motion: &str) -> bool {
    motion.starts_with("preset:") && motion.matches(':').count() >= 2
}

/// Why Tripo Studio would refuse these settings, in plain words, or `None`.
pub fn studio_problem(settings: &TripoStudioSettings) -> Option<String> {
    let model = settings.model;
    if settings.quad && model == StudioModel::SmartMeshP1 {
        return Some("Smart Mesh P1 makes triangles only. Turn quad off.".to_string());
    }
    if settings.symmetry && model != StudioModel::SmartMeshP2 {
        return Some("Only Smart Mesh P2 takes symmetry. Turn it off.".to_string());
    }
    if settings.geometry_quality == TripoGeometryQuality::Detailed && model != StudioModel::HdV31 {
        return Some("Detailed geometry is for HD v3.1 only.".to_string());
    }
    if settings.face_limit > 0 {
        let high = model.max_faces(settings.quad, settings.geometry_quality);
        if !(STUDIO_MIN_FACES..=high).contains(&settings.face_limit) {
            let topology = if settings.quad { "quads" } else { "triangles" };
            return Some(format!(
                "{} with {topology} takes a face limit from {} to {}, or 0 to fit the workspace's triangles per model.",
                model.label(),
                crate::presets::group(STUDIO_MIN_FACES),
                crate::presets::group(high)
            ));
        }
    }
    if let Some(rig) = &settings.rig {
        if rig.animations.len() > STUDIO_MAX_ANIMATIONS {
            return Some(format!(
                "Retarget at most {STUDIO_MAX_ANIMATIONS} animations in one send."
            ));
        }
        for (n, motion) in rig.animations.iter().enumerate() {
            let name = motion_name(motion);
            if motion.trim() != motion
                || motion.is_empty()
                || motion.len() > MAX_MOTION_ID
                || name.is_empty()
            {
                return Some(format!("{motion:?} is not a motion id."));
            }
            if rig.animations[..n].iter().any(|m| motion_name(m) == name) {
                return Some(format!("The animation {name} is asked for twice."));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests;
