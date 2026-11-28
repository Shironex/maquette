//! The arguments of the sending tools, as agents pass them.

use rmcp::schemars;
use serde::Deserialize;
use serde_json::Value;

/// Where a model gets made.
#[derive(Debug, Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderArg {
    Tripo,
    Meshy,
    ByHand,
    /// Tripo Studio, run by an agent that has the Tripo Studio MCP.
    TripoStudio,
}

#[derive(Debug, Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ServiceArg {
    Tripo,
    Meshy,
}

#[derive(Debug, Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum VariantArg {
    Prop,
    Character,
}

/// Tripo Studio's mesh tab for a By hand send.
#[derive(Debug, Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum MeshArg {
    HdModel,
    SmartMesh,
}

/// The rig Tripo Studio adds to a By hand send.
#[derive(Debug, Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RigArg {
    Biped,
    Quadruped,
    MultiLegged,
    None,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SendTo3dArgs {
    /// The project id.
    pub project: String,
    /// The asset id, as list_assets returns it.
    pub asset: String,
    /// "tripo" or "meshy" spend credits and always wait for a person to approve
    /// them in the app; "by-hand" writes a handoff folder and spends nothing;
    /// "tripo-studio" spends Tripo Studio subscription credits, waits for a person
    /// to approve, then for an agent with the Tripo Studio MCP to run it.
    pub provider: ProviderArg,
    /// By hand only: whose web app the settings card is for, "tripo" by default.
    pub service: Option<ServiceArg>,
    /// "prop" or "character". By default from the asset's kind.
    pub variant: Option<VariantArg>,
    /// Images relative to the project folder (for example "refs/lantern_front.png"),
    /// front first, at most 4. By default the asset's own refs.
    #[serde(default)]
    pub images: Vec<String>,
    /// Preset fields to change for this send only, named as in the workspace preset,
    /// for example {"faceLimit": 20000, "rig": false} for Tripo or
    /// {"aiModel": "meshy-6", "targetPolycount": 30000} for Meshy.
    pub overrides: Option<serde_json::Map<String, Value>>,
    /// Meshy only: text that guides the texture, at most 800 characters.
    pub prompt: Option<String>,
    /// By hand on Tripo only: the Tripo Studio tab, "hd-model" or "smart-mesh" (Smart
    /// Mesh (P2.0)). By default Smart Mesh for a P series or smart low poly preset, else
    /// HD Model.
    pub mesh: Option<MeshArg>,
    /// By hand on Tripo only: the rig Tripo Studio adds, "biped" (Mixamo skeleton),
    /// "quadruped", "multi-legged" or "none". By default biped for a character preset
    /// that rigs, else none.
    pub rig: Option<RigArg>,
    /// Tripo Studio only: settings to change for this send, laid over what the Tripo
    /// preset (with its overrides) says in Studio terms. Fields: model ("v3.1-20260211",
    /// "v3.0-20250812", "v2.5-20250123", "Nexus-v1.0-20260214" for Smart Mesh P1,
    /// "Nexus-v2.0-20260801" for Smart Mesh P2), geometryQuality ("standard" or
    /// "detailed", HD v3.1 only), quad (not P1), symmetry (P2 only), faceLimit (0 leaves
    /// it to Tripo, else 500 up to the model's maximum), texture, textureQuality
    /// ("standard", "detailed" or "extreme": 2K, 4K, 8K), pbr, delight, rig (null for none,
    /// or {"topology": "biped", "spec": "mixamo", "animations": ["preset:idle"]}, at most
    /// 5 animations). For example {"model": "Nexus-v2.0-20260801", "quad": true}.
    pub studio_settings: Option<serde_json::Map<String, Value>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BatchItemArg {
    /// The asset id, as list_assets returns it.
    pub asset: String,
    /// "prop" or "character". By default from the asset's kind.
    pub variant: Option<VariantArg>,
    /// Images relative to the project folder, front first, at most 4. By default the
    /// asset's own refs.
    #[serde(default)]
    pub images: Vec<String>,
    /// Preset fields to change for this asset only, laid over the batch settings, for
    /// example {"faceLimit": 2000, "pbr": false}.
    pub overrides: Option<serde_json::Map<String, Value>>,
    /// Meshy only: text that guides this asset's texture, at most 800 characters.
    pub prompt: Option<String>,
    /// By hand on Tripo only: this asset's Tripo Studio tab, over the batch's.
    pub mesh: Option<MeshArg>,
    /// By hand on Tripo only: this asset's rig, over the batch's.
    pub rig: Option<RigArg>,
    /// Tripo Studio only: this asset's Studio settings, over the batch's.
    pub studio_settings: Option<serde_json::Map<String, Value>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SendBatchArgs {
    /// The project id.
    pub project: String,
    /// The same provider for every asset. "tripo" or "meshy" spend credits and wait for one
    /// approval in the app for the whole batch; "by-hand" writes one handoff folder per asset.
    pub provider: ProviderArg,
    /// By hand only: whose web app the settings cards are for, "tripo" by default.
    pub service: Option<ServiceArg>,
    /// One model per asset, at most 24.
    pub items: Vec<BatchItemArg>,
    /// Preset fields to change for this batch only, laid over both the prop and the
    /// character preset, for example {"faceLimit": 20000}. An item's own overrides
    /// go on top of these.
    pub overrides: Option<serde_json::Map<String, Value>>,
    /// By hand on Tripo only: the Tripo Studio tab for every asset, "hd-model" or
    /// "smart-mesh". By default from each asset's preset.
    pub mesh: Option<MeshArg>,
    /// By hand on Tripo only: the rig for every asset, "biped", "quadruped",
    /// "multi-legged" or "none". By default biped for characters that rig, else none.
    pub rig: Option<RigArg>,
    /// Tripo Studio only: Studio settings for every asset, laid over what each
    /// asset's Tripo preset says in Studio terms (fields as on send_to_3d).
    pub studio_settings: Option<serde_json::Map<String, Value>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProviderJobArgs {
    /// The job id that send_to_3d returned, for example "stone-lantern-2". Job ids
    /// are numbered per project, so pass project with it.
    pub id: Option<String>,
    /// With an id: the project the send is in (every send answer carries it). Left
    /// out, the id must be a send of one project only. Without an id: every send in
    /// this project, newest last.
    pub project: Option<String>,
    /// With project: only this asset's sends.
    pub asset: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CancelJobsArgs {
    /// The job ids that send_to_3d, send_batch_to_3d or the redo tools
    /// returned, 1 to 50, all of one project.
    pub ids: Vec<String>,
    /// The project the sends are in. Job ids are numbered per project; left
    /// out, each id must be a send of one project only.
    pub project: Option<String>,
}
