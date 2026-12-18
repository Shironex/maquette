//! What a model made in Tripo Studio costs in Studio credits, from Tripo's
//! published reference rules (as of November 2026). Both a Tripo Studio
//! send and a By hand send on the Tripo site use this one table, so the
//! two always agree. They are estimates: Studio reports no balance, and an
//! agent's reported figure replaces the estimate when it has one.

use super::settings::{StudioModel, TripoStudioSettings};
use crate::handoff::options::{StudioMesh, StudioRig, StudioSettings};
use crate::presets::{TripoGeometryQuality, TripoPreset, TripoTextureQuality};

/// HD image or multiview to model.
const HD: f64 = 15.0;
const SMART_MESH_P1: f64 = 35.0;
const SMART_MESH_P2: f64 = 100.0;
/// A texture at 2K, 4K and 8K, in total.
const TEXTURE_2K: f64 = 10.0;
const TEXTURE_4K: f64 = 20.0;
const TEXTURE_8K: f64 = 30.0;
const PBR: f64 = 5.0;
/// HD only.
const HD_QUAD: f64 = 5.0;
const HD_DETAILED: f64 = 15.0;
const RIG: f64 = 20.0;
/// Retargeting a clip onto a rig is free.
const RETARGET: f64 = 0.0;

/// Which base price a model starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Hd,
    SmartMeshP1,
    SmartMeshP2,
}

/// What a Studio model asks for, as far as the price goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StudioCost {
    pub family: Family,
    /// The texture size, `None` without a texture.
    pub texture: Option<TripoTextureQuality>,
    pub pbr: bool,
    pub quad: bool,
    pub detailed: bool,
    pub rig: bool,
    pub animations: usize,
}

impl StudioCost {
    /// The model alone: without the rig and its clips.
    pub fn model_only(self) -> Self {
        Self {
            rig: false,
            animations: 0,
            ..self
        }
    }

    /// Credits, from the reference rules.
    pub fn credits(self) -> f64 {
        let hd = self.family == Family::Hd;
        let mut credits = match self.family {
            Family::Hd => HD,
            Family::SmartMeshP1 => SMART_MESH_P1,
            Family::SmartMeshP2 => SMART_MESH_P2,
        };
        if let Some(quality) = self.texture {
            credits += match quality {
                TripoTextureQuality::Standard => TEXTURE_2K,
                TripoTextureQuality::Detailed => TEXTURE_4K,
                TripoTextureQuality::Extreme => TEXTURE_8K,
            };
            if self.pbr {
                credits += PBR;
            }
        }
        if hd && self.quad {
            credits += HD_QUAD;
        }
        if hd && self.detailed {
            credits += HD_DETAILED;
        }
        if self.rig {
            credits += RIG + RETARGET * self.animations as f64;
        }
        credits
    }

    /// What it buys, in a few words: "HD model, 2K texture, PBR, rig".
    pub fn what(self) -> String {
        let mut parts = vec![
            match self.family {
                Family::Hd => "HD model",
                Family::SmartMeshP1 => "Smart Mesh P1",
                Family::SmartMeshP2 => "Smart Mesh P2",
            }
            .to_string(),
        ];
        if self.family == Family::Hd && self.detailed {
            parts.push("detailed geometry".to_string());
        }
        if self.family == Family::Hd && self.quad {
            parts.push("quads".to_string());
        }
        match self.texture {
            None => parts.push("no texture".to_string()),
            Some(quality) => {
                parts.push(format!("{} texture", texture_size(quality)));
                if self.pbr {
                    parts.push("PBR".to_string());
                }
            }
        }
        if self.rig {
            parts.push("rig".to_string());
        }
        parts.join(", ")
    }
}

/// 2K, 4K or 8K.
pub fn texture_size(quality: TripoTextureQuality) -> &'static str {
    match quality {
        TripoTextureQuality::Standard => "2K",
        TripoTextureQuality::Detailed => "4K",
        TripoTextureQuality::Extreme => "8K",
    }
}

impl TripoStudioSettings {
    /// What these settings cost, as far as the price goes.
    pub fn cost(&self) -> StudioCost {
        StudioCost {
            family: match self.model {
                StudioModel::SmartMeshP1 => Family::SmartMeshP1,
                StudioModel::SmartMeshP2 => Family::SmartMeshP2,
                _ => Family::Hd,
            },
            texture: self.texture.then_some(self.texture_quality),
            pbr: self.texture && self.pbr,
            quad: self.quad,
            detailed: self.model == StudioModel::HdV31
                && self.geometry_quality == TripoGeometryQuality::Detailed,
            rig: self.rig.is_some(),
            animations: self.animations().len(),
        }
    }

    /// The estimate for the whole send.
    pub fn credits(&self) -> f64 {
        self.cost().credits()
    }
}

/// What a By hand send on the Tripo site costs, from the card it was handed
/// out with: Smart Mesh is the P2.0 tab, the card asks for triangles, and
/// HD's Ultra Mesh Quality counts as detailed geometry where the card
/// shows it (not on the legacy v2 models, which also have one texture size).
pub fn by_hand_cost(preset: &TripoPreset, studio: StudioSettings) -> StudioCost {
    let hd = studio.mesh == StudioMesh::HdModel;
    let legacy = hd && preset.model.starts_with("v2");
    let quality = if legacy {
        TripoTextureQuality::Standard
    } else {
        preset.texture_quality
    };
    StudioCost {
        family: if hd { Family::Hd } else { Family::SmartMeshP2 },
        texture: preset.texture.then_some(quality),
        pbr: preset.texture && preset.pbr,
        quad: false,
        detailed: hd && !legacy && preset.geometry_quality == TripoGeometryQuality::Detailed,
        rig: studio.rig != StudioRig::None,
        animations: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::PresetVariant;
    use crate::studio::settings::{StudioRigSpec, StudioRigging, StudioTopology};

    fn settings(model: StudioModel) -> TripoStudioSettings {
        let mut s = TripoStudioSettings::from_preset(&TripoPreset::prop(), PresetVariant::Prop);
        s.model = model;
        s
    }

    #[test]
    fn hd_adds_texture_pbr_quads_and_detailed_geometry() {
        let mut s = settings(StudioModel::HdV31);
        // 15 + 2K 10 + PBR 5.
        assert_eq!(s.credits(), 30.0);
        s.texture_quality = TripoTextureQuality::Detailed;
        assert_eq!(s.credits(), 40.0);
        s.texture_quality = TripoTextureQuality::Extreme;
        assert_eq!(s.credits(), 50.0);
        s.quad = true;
        s.geometry_quality = TripoGeometryQuality::Detailed;
        assert_eq!(s.credits(), 70.0);
        s.texture = false;
        // PBR does not count without a texture.
        assert_eq!(s.credits(), 35.0);
    }

    #[test]
    fn smart_mesh_has_its_own_base_and_no_hd_extras() {
        let mut p1 = settings(StudioModel::SmartMeshP1);
        p1.texture = false;
        assert_eq!(p1.credits(), 35.0);
        let mut p2 = settings(StudioModel::SmartMeshP2);
        p2.quad = true;
        p2.pbr = false;
        assert_eq!(p2.credits(), 110.0);
        assert_eq!(p2.cost().what(), "Smart Mesh P2, 2K texture");
    }

    #[test]
    fn a_rig_costs_twenty_and_its_clips_nothing() {
        let mut s = settings(StudioModel::HdV30);
        s.rig = Some(StudioRigging {
            topology: StudioTopology::Biped,
            spec: StudioRigSpec::Mixamo,
            animations: vec!["preset:idle".into(), "preset:walk".into()],
        });
        assert_eq!(s.credits(), 50.0);
        assert_eq!(s.cost().model_only().credits(), 30.0);
        assert_eq!(s.cost().what(), "HD model, 2K texture, PBR, rig");
    }

    #[test]
    fn by_hand_reads_the_card_settings_on_the_same_table() {
        let preset = TripoPreset::character();
        let studio = StudioSettings::defaults(&preset, PresetVariant::Character);
        assert_eq!(by_hand_cost(&preset, studio).credits(), 50.0);
        let smart = StudioSettings {
            mesh: StudioMesh::SmartMesh,
            rig: StudioRig::None,
        };
        assert_eq!(by_hand_cost(&TripoPreset::prop(), smart).credits(), 115.0);
        let mut legacy = TripoPreset::prop();
        legacy.model = "v2.5-20250123".into();
        legacy.texture_quality = TripoTextureQuality::Extreme;
        legacy.geometry_quality = TripoGeometryQuality::Detailed;
        let hd = StudioSettings {
            mesh: StudioMesh::HdModel,
            rig: StudioRig::None,
        };
        assert_eq!(by_hand_cost(&legacy, hd).credits(), 30.0);
    }
}
