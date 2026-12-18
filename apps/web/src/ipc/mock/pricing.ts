/**
 * The price lists the core estimates sends with, for mock mode: Tripo's H
 * series table and Meshy's pricing page. Mirrors
 * crates/maquette-core/src/providers/pricing.rs.
 */
import type {
  MeshyPreset,
  PresetVariant,
  Provider,
  ProviderId,
  TripoPreset,
  TripoStudioSettings,
} from '../client';

export function tripoCredits(preset: TripoPreset, variant: PresetVariant): number {
  const legacy = preset.model.startsWith('v2');
  const pSeries = /^p/i.test(preset.model);
  let credits = 20;
  if (preset.texture) {
    credits += 10;
    if (!legacy) credits += { standard: 0, detailed: 10, extreme: 20 }[preset.textureQuality];
  }
  if (!legacy && !pSeries) {
    if (preset.geometryQuality === 'detailed') credits += 20;
    if (preset.smartLowPoly) credits += 10;
  }
  if (variant === 'character' && preset.rig) {
    credits += 25 + 10 * Math.min(preset.animations.length, 5);
  }
  return credits;
}

export function meshyCredits(preset: MeshyPreset, variant: PresetVariant): number {
  const cheap = preset.aiModel.startsWith('meshy-t') || preset.aiModel === 'meshy-6-lite';
  const k8 = preset.textureResolution === '8k';
  let credits = cheap
    ? preset.shouldTexture
      ? k8
        ? 20
        : 15
      : 5
    : preset.shouldTexture
      ? k8
        ? 35
        : 30
      : 20;
  if (variant === 'character' && preset.rig) credits += 5;
  return credits;
}

/**
 * What a By hand send costs on the provider's site, paid from a
 * subscription. Mirrors crates/maquette-core/src/providers/subscription.rs.
 */
export function webCost(
  service: ProviderId,
  tripo: TripoPreset | null,
  meshy: MeshyPreset | null
): { credits: number; what: string } {
  if (service === 'tripo') {
    return (tripo?.texture ?? true)
      ? { credits: 30, what: 'textured image to 3D' }
      : { credits: 20, what: 'image to 3D, no texture' };
  }
  return meshy?.shouldTexture
    ? { credits: 30, what: 'mesh and texture' }
    : { credits: 20, what: 'mesh only' };
}

/**
 * What a Tripo Studio send costs, from Tripo's reference table. Mirrors
 * crates/maquette-providers/src/studio/credits.rs.
 */
export function studioCredits(settings: TripoStudioSettings): number {
  const hd = settings.model.startsWith('v');
  let credits = hd ? 15 : settings.model.startsWith('Nexus-v1') ? 35 : 100;
  if (settings.texture) {
    credits += { standard: 10, detailed: 20, extreme: 30 }[settings.textureQuality];
    if (settings.pbr) credits += 5;
  }
  if (hd && settings.quad) credits += 5;
  if (settings.model === 'v3.1-20260211' && settings.geometryQuality === 'detailed') credits += 15;
  if (settings.rig) credits += 20;
  return credits;
}

/** What a send should cost; null for By hand. */
export function estimate(
  provider: Provider,
  variant: PresetVariant,
  tripo: TripoPreset | null,
  meshy: MeshyPreset | null,
  studio: TripoStudioSettings | null = null
): number | null {
  if (provider === 'tripo-studio') return studio ? studioCredits(studio) : null;
  if (provider === 'tripo' && tripo) return tripoCredits(tripo, variant);
  if (provider === 'meshy' && meshy) return meshyCredits(meshy, variant);
  return null;
}
