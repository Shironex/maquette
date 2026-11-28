//! Building the send requests from tool arguments.

use crate::mcp::tools::ToolError;
use maquette_core::providers::{
    BatchItem, BatchRequest, MeshyPreset, PresetVariant, Provider, ProviderId, SendRequest,
    StudioChoice, StudioMesh, StudioRig, TripoPreset, TripoStudioSettings,
};
use serde::Serialize;
use serde_json::Value;

use super::{MeshArg, ProviderArg, RigArg, SendBatchArgs, SendTo3dArgs, ServiceArg, VariantArg};
use crate::commands::providers;
use crate::mcp::host::Host;
use crate::mcp::tools::{to_value, workspace};

/// Lays `overrides` over a preset, refusing names the preset does not have.
pub(super) fn with_overrides<T: Serialize + serde::de::DeserializeOwned>(
    base: &T,
    overrides: Option<&serde_json::Map<String, Value>>,
) -> Result<T, String> {
    let Some(overrides) = overrides.filter(|o| !o.is_empty()) else {
        return serde_json::from_value(to_value(base)).map_err(|e| e.to_string());
    };
    let mut value = to_value(base);
    let Some(fields) = value.as_object_mut() else {
        return Err("The preset could not be read.".to_string());
    };
    for (key, field) in overrides {
        if !fields.contains_key(key) {
            let mut known: Vec<&str> = fields.keys().map(String::as_str).collect();
            known.sort_unstable();
            return Err(format!(
                "There is no preset setting {key:?}. The settings are {}.",
                known.join(", ")
            ));
        }
        fields.insert(key.clone(), field.clone());
    }
    serde_json::from_value(value).map_err(|e| format!("The overrides do not fit the preset. {e}"))
}

/// The Tripo Studio tab and rig an agent asked for, refused unless the send
/// is By hand on Tripo.
pub(super) fn studio_choice(
    provider: Provider,
    service: ProviderId,
    mesh: Option<MeshArg>,
    rig: Option<RigArg>,
) -> Result<Option<StudioChoice>, String> {
    if mesh.is_none() && rig.is_none() {
        return Ok(None);
    }
    if provider != Provider::ByHand || service != ProviderId::Tripo {
        return Err(
            "mesh and rig are Tripo Studio settings: they only go with provider \"by-hand\" on Tripo."
                .to_string(),
        );
    }
    Ok(Some(StudioChoice {
        mesh: mesh.map(|m| match m {
            MeshArg::HdModel => StudioMesh::HdModel,
            MeshArg::SmartMesh => StudioMesh::SmartMesh,
        }),
        rig: rig.map(|r| match r {
            RigArg::Biped => StudioRig::Biped,
            RigArg::Quadruped => StudioRig::Quadruped,
            RigArg::MultiLegged => StudioRig::MultiLegged,
            RigArg::None => StudioRig::None,
        }),
    }))
}

/// Where a provider argument sends: the provider, and for By hand whose
/// site (`service`), Tripo unless Meshy.
fn provider_of(provider: ProviderArg, service: Option<ServiceArg>) -> (Provider, ProviderId) {
    match provider {
        ProviderArg::Tripo => (Provider::Tripo, ProviderId::Tripo),
        ProviderArg::Meshy => (Provider::Meshy, ProviderId::Meshy),
        ProviderArg::TripoStudio => (Provider::TripoStudio, ProviderId::Tripo),
        ProviderArg::ByHand => (
            Provider::ByHand,
            match service {
                Some(ServiceArg::Meshy) => ProviderId::Meshy,
                _ => ProviderId::Tripo,
            },
        ),
    }
}

/// The Tripo Studio settings of a send: what `preset` says in Studio terms
/// with `overrides` laid over it. `None` for any other provider, which
/// refuses the overrides.
pub(super) fn studio_settings(
    provider: Provider,
    preset: Option<&TripoPreset>,
    variant: PresetVariant,
    overrides: &[Option<&serde_json::Map<String, Value>>],
) -> Result<Option<TripoStudioSettings>, String> {
    let given = overrides.iter().flatten().any(|o| !o.is_empty());
    let Some(preset) = preset.filter(|_| provider == Provider::TripoStudio) else {
        if given {
            return Err(
                "studioSettings are Tripo Studio settings: they only go with provider \"tripo-studio\"."
                    .to_string(),
            );
        }
        return Ok(None);
    };
    let mut settings = TripoStudioSettings::from_preset(preset, variant);
    for layer in overrides {
        settings = with_overrides(&settings, *layer)?;
    }
    Ok(Some(settings))
}

/// Builds the send an agent asked for, filling in what it left out.
pub(super) fn send_request(host: &dyn Host, args: &SendTo3dArgs) -> Result<SendRequest, ToolError> {
    let (_, config) = workspace(host)?;
    let options =
        providers::send_options(host.session(), host.studio(), &args.project, &args.asset)?;
    let variant = match args.variant {
        Some(VariantArg::Prop) => PresetVariant::Prop,
        Some(VariantArg::Character) => PresetVariant::Character,
        None => options.variant,
    };
    let images = if args.images.is_empty() {
        options.suggested.clone()
    } else {
        args.images.clone()
    };
    if images.is_empty() {
        return Err(format!(
            "{} has no refs of its own yet. Pass images, for example [\"refs/{}_front.png\"].",
            options.asset.name,
            options.asset.id.replace('-', "_")
        )
        .into());
    }
    let (provider, service) = provider_of(args.provider, args.service);
    let overrides = args.overrides.as_ref();
    let (tripo, meshy): (Option<TripoPreset>, Option<MeshyPreset>) = match service {
        ProviderId::Tripo => (
            Some(with_overrides(config.providers.tripo(variant), overrides)?),
            None,
        ),
        ProviderId::Meshy => (
            None,
            Some(with_overrides(config.providers.meshy(variant), overrides)?),
        ),
    };
    Ok(SendRequest {
        project: args.project.clone(),
        asset: options.asset.id,
        provider,
        service,
        variant,
        images,
        prompt: args.prompt.clone(),
        redo_of: None,
        studio: studio_choice(provider, service, args.mesh, args.rig)?,
        tripo_studio: studio_settings(
            provider,
            tripo.as_ref(),
            variant,
            &[args.studio_settings.as_ref()],
        )?,
        tripo,
        meshy,
    })
}

fn variant(arg: Option<VariantArg>, fallback: PresetVariant) -> PresetVariant {
    match arg {
        Some(VariantArg::Prop) => PresetVariant::Prop,
        Some(VariantArg::Character) => PresetVariant::Character,
        None => fallback,
    }
}

/// Builds the batch an agent asked for: each asset's own refs and kind
/// unless given, one preset per variant with the overrides laid over both,
/// and an asset's own overrides laid over its variant's preset.
pub(super) fn batch_request(
    host: &dyn Host,
    args: &SendBatchArgs,
) -> Result<BatchRequest, ToolError> {
    let (_, config) = workspace(host)?;
    let ids: Vec<String> = args.items.iter().map(|i| i.asset.clone()).collect();
    let options = providers::batch_options(host.session(), host.studio(), &args.project, &ids)?;
    let (provider, service) = provider_of(args.provider, args.service);
    let overrides = args.overrides.as_ref();
    let p = &config.providers;
    let tripo = service == ProviderId::Tripo;
    let tripo_for = |variant| with_overrides(p.tripo(variant), overrides);
    let meshy_for = |variant| with_overrides(p.meshy(variant), overrides);
    let studio_for = |variant| -> Result<Option<TripoStudioSettings>, String> {
        let preset = tripo.then(|| tripo_for(variant)).transpose()?;
        studio_settings(
            provider,
            preset.as_ref(),
            variant,
            &[args.studio_settings.as_ref()],
        )
    };
    let mut items = Vec::new();
    for arg in &args.items {
        let Some(found) = options.items.iter().find(|o| o.asset.id == arg.asset) else {
            return Err(format!("{} is in the batch twice.", arg.asset).into());
        };
        let images = if arg.images.is_empty() {
            found.suggested.clone()
        } else {
            arg.images.clone()
        };
        if images.is_empty() {
            return Err(format!(
                "{} has no refs of its own yet. Pass its images, for example [\"refs/{}.png\"].",
                found.asset.name,
                found.asset.id.replace('-', "_")
            )
            .into());
        }
        let variant = variant(arg.variant, found.variant);
        let own = arg.overrides.as_ref().filter(|o| !o.is_empty());
        let name = &found.asset.name;
        let tag = |err: String| format!("{name}: {err}");
        // Only an item with overrides or Studio settings of its own carries
        // its own; the others take the batch's per variant.
        let own_settings = arg.studio_settings.as_ref().filter(|o| !o.is_empty());
        let own_studio = match (own, own_settings) {
            (None, None) => Ok(None),
            _ => tripo_for(variant).and_then(|preset| {
                let preset = match own {
                    Some(o) => with_overrides(&preset, Some(o))?,
                    None => preset,
                };
                studio_settings(
                    provider,
                    Some(&preset),
                    variant,
                    &[args.studio_settings.as_ref(), own_settings],
                )
            }),
        };
        items.push(BatchItem {
            asset: found.asset.id.clone(),
            variant,
            images,
            tripo: own
                .filter(|_| tripo)
                .map(|o| with_overrides(&tripo_for(variant)?, Some(o)))
                .transpose()
                .map_err(tag)?,
            meshy: own
                .filter(|_| !tripo)
                .map(|o| with_overrides(&meshy_for(variant)?, Some(o)))
                .transpose()
                .map_err(tag)?,
            prompt: arg.prompt.clone(),
            redo_of: None,
            studio: studio_choice(provider, service, arg.mesh, arg.rig).map_err(tag)?,
            tripo_studio: own_studio.map_err(tag)?,
        });
    }
    Ok(BatchRequest {
        project: args.project.clone(),
        provider,
        service,
        items,
        tripo_prop: tripo.then(|| tripo_for(PresetVariant::Prop)).transpose()?,
        tripo_character: tripo
            .then(|| tripo_for(PresetVariant::Character))
            .transpose()?,
        meshy_prop: (!tripo)
            .then(|| meshy_for(PresetVariant::Prop))
            .transpose()?,
        meshy_character: (!tripo)
            .then(|| meshy_for(PresetVariant::Character))
            .transpose()?,
        studio: studio_choice(provider, service, args.mesh, args.rig)?,
        tripo_studio_prop: studio_for(PresetVariant::Prop)?,
        tripo_studio_character: studio_for(PresetVariant::Character)?,
    })
}
