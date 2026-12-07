//! What a send's record says about the model it asked for, for the inbox
//! checks: the maps, the texture size, where it was made and, for a Tripo
//! Studio character, the clips it asked for.

use super::{Provider, ProviderJob};
use crate::presets::{MeshyTexture, ProviderId, TripoTextureQuality};
use crate::studio::settings::motion_name;
use maquette_model::sends::{SendNotes, SentMaps, SentTo};

/// What a send's settings say about the model it asked for.
pub fn send_notes(job: &ProviderJob) -> SendNotes {
    let tripo = job
        .tripo
        .as_ref()
        .filter(|_| job.service == ProviderId::Tripo);
    let meshy = job
        .meshy
        .as_ref()
        .filter(|_| job.service == ProviderId::Meshy);
    let studio = job
        .tripo_studio
        .as_ref()
        .filter(|_| job.provider == Provider::TripoStudio);
    let (texture, pbr, large_textures) = match (tripo, meshy) {
        _ if studio.is_some() => studio.map_or((true, true, false), |s| {
            (
                s.texture,
                s.texture && s.pbr,
                s.texture_quality != TripoTextureQuality::Standard,
            )
        }),
        (Some(t), _) => (
            t.texture,
            t.pbr,
            t.texture_quality != TripoTextureQuality::Standard,
        ),
        (None, Some(m)) => (
            m.should_texture,
            m.enable_pbr,
            m.texture_resolution != MeshyTexture::K2,
        ),
        (None, None) => (true, true, false),
    };
    let maps = if !texture {
        SentMaps::NoTexture
    } else if !pbr {
        SentMaps::NoPbr
    } else {
        SentMaps::Any
    };
    let by_hand = job.provider == Provider::ByHand;
    SendNotes {
        maps,
        large_textures: large_textures && texture,
        by_hand_tripo: by_hand && job.service == ProviderId::Tripo,
        sent_to: match job.service {
            ProviderId::Tripo => SentTo::Tripo,
            ProviderId::Meshy => SentTo::Meshy,
        },
        by_hand,
        split: job.split.is_some(),
        retexture_of: None,
        clips: studio.map_or_else(Vec::new, |s| {
            s.animations()
                .iter()
                .map(|m| motion_name(m).to_string())
                .collect()
        }),
    }
}
