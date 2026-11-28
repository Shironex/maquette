//! What a By hand send costs on the provider's own site, paid from a web
//! subscription or a student plan instead of API credits. Those credits are
//! far cheaper than the API's. Tripo's come from its published reference
//! rules, the same table a Tripo Studio send uses ([`crate::studio::credits`]),
//! so both agree; Meshy's site publishes no per setting table, so its rows
//! are round numbers to update by hand when a plan changes. The credits
//! ledger keeps these sends apart from API spend.

use super::handoff::options::StudioSettings;
use super::presets::{MeshyPreset, PresetVariant, ProviderId, TripoPreset};
use super::studio::credits::by_hand_cost;

/// One row of the Meshy table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WebCost {
    /// True for a textured model, false for the bare mesh.
    pub textured: bool,
    pub credits: f64,
    /// What the row is, in the site's words.
    pub what: &'static str,
}

/// Credits per generation on Meshy's site, as of October 2026. Edit here.
pub const MESHY_WEB_COSTS: [WebCost; 2] = [
    WebCost {
        textured: false,
        credits: 20.0,
        what: "mesh only",
    },
    WebCost {
        textured: true,
        credits: 30.0,
        what: "mesh and texture",
    },
];

/// What a By hand send costs on the site, and what that buys in a few words.
#[derive(Debug, Clone, PartialEq)]
pub struct SiteCost {
    pub credits: f64,
    pub what: String,
}

/// The cost of a By hand send with these settings. On Tripo it follows the
/// Studio settings on its card (`studio`, else what the preset says).
pub fn web_cost(
    service: ProviderId,
    variant: PresetVariant,
    tripo: Option<&TripoPreset>,
    meshy: Option<&MeshyPreset>,
    studio: Option<StudioSettings>,
) -> Option<SiteCost> {
    match service {
        ProviderId::Tripo => {
            let preset = tripo.cloned().unwrap_or_else(TripoPreset::prop);
            let studio = studio.unwrap_or_else(|| StudioSettings::defaults(&preset, variant));
            let cost = by_hand_cost(&preset, studio);
            Some(SiteCost {
                credits: cost.credits(),
                what: cost.what(),
            })
        }
        ProviderId::Meshy => {
            let textured = meshy.is_some_and(|m| m.should_texture);
            MESHY_WEB_COSTS
                .iter()
                .find(|c| c.textured == textured)
                .map(|c| SiteCost {
                    credits: c.credits,
                    what: c.what.to_string(),
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handoff::options::{StudioMesh, StudioRig};

    #[test]
    fn meshy_has_a_textured_and_a_bare_row() {
        for textured in [true, false] {
            let rows = MESHY_WEB_COSTS
                .iter()
                .filter(|c| c.textured == textured)
                .count();
            assert_eq!(rows, 1, "textured {textured}");
        }
    }

    #[test]
    fn the_settings_pick_the_cost() {
        let tripo = TripoPreset::prop();
        let cost = web_cost(
            ProviderId::Tripo,
            PresetVariant::Prop,
            Some(&tripo),
            None,
            None,
        )
        .expect("tripo");
        assert_eq!(cost.credits, 30.0);
        assert_eq!(cost.what, "HD model, 2K texture, PBR");
        let smart = StudioSettings {
            mesh: StudioMesh::SmartMesh,
            rig: StudioRig::Biped,
        };
        let cost = web_cost(
            ProviderId::Tripo,
            PresetVariant::Character,
            Some(&tripo),
            None,
            Some(smart),
        )
        .expect("tripo");
        assert_eq!(cost.credits, 135.0, "P2 100, 2K 10, PBR 5, rig 20");

        let mut meshy = MeshyPreset::prop();
        meshy.should_texture = false;
        let cost = web_cost(
            ProviderId::Meshy,
            PresetVariant::Prop,
            None,
            Some(&meshy),
            None,
        )
        .expect("meshy");
        assert_eq!(cost.credits, 20.0);
        assert_eq!(cost.what, "mesh only");
    }
}
