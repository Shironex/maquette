/**
 * Tripo Studio (agent): the settings a send asks the Studio MCP for, in
 * Studio's own words, and the rules the core checks them with. The rules
 * follow crates/maquette-providers/src/studio/settings.rs, so a form built
 * on them never produces a request the core refuses.
 */
import type {
  PresetVariant,
  StudioModel,
  StudioRigging,
  StudioRigSpec,
  StudioStep,
  StudioTopology,
  TripoGeometryQuality,
  TripoPreset,
  TripoStudioSettings,
  TripoTextureQuality,
} from '@/ipc/client';
import { formatCount } from '@/lib/format';

/** The lowest face limit the Studio MCP takes. */
export const STUDIO_MIN_FACES = 500;
/** Clips one send retargets at most, one task each. */
export const STUDIO_MAX_ANIMATIONS = 5;

export interface StudioModelInfo {
  value: StudioModel;
  label: string;
  /** One line on when to pick it. */
  note: string;
  mesh: 'hd' | 'smart';
}

/** The models, in the order Studio lists them. */
export const STUDIO_MODELS: readonly StudioModelInfo[] = [
  { value: 'v3.1-20260211', label: 'HD Model v3.1', note: 'Latest high detail model', mesh: 'hd' },
  { value: 'v3.0-20250812', label: 'HD Model v3.0', note: 'Previous stable version', mesh: 'hd' },
  {
    value: 'v2.5-20250123',
    label: 'HD Model v2.5',
    note: 'Legacy, for older projects',
    mesh: 'hd',
  },
  {
    value: 'Nexus-v2.0-20260801',
    label: 'Smart Mesh P2',
    note: 'Game ready, quads or triangles, symmetry',
    mesh: 'smart',
  },
  {
    value: 'Nexus-v1.0-20260214',
    label: 'Smart Mesh P1',
    note: 'Low poly, triangles, up to 20,000 faces',
    mesh: 'smart',
  },
];

export const STUDIO_TEXTURE_SIZES: { value: TripoTextureQuality; label: string }[] = [
  { value: 'standard', label: '2K' },
  { value: 'detailed', label: '4K' },
  { value: 'extreme', label: '8K' },
];

export const STUDIO_GEOMETRY: { value: TripoGeometryQuality; label: string }[] = [
  { value: 'standard', label: 'Standard' },
  { value: 'detailed', label: 'Detailed' },
];

export const STUDIO_TOPOLOGIES: { value: StudioTopology; label: string }[] = [
  { value: 'biped', label: 'Biped' },
  { value: 'quadruped', label: 'Quadruped' },
  { value: 'hexapod', label: 'Hexapod' },
  { value: 'octopod', label: 'Octopod' },
  { value: 'avian', label: 'Avian' },
  { value: 'serpentine', label: 'Serpentine' },
  { value: 'aquatic', label: 'Aquatic' },
  { value: 'others', label: 'Others' },
];

/** The bone naming, as Studio calls it: its convention. */
export const STUDIO_CONVENTIONS: { value: StudioRigSpec; label: string }[] = [
  { value: 'tripo', label: 'Tripo' },
  { value: 'mixamo', label: 'Mixamo' },
  { value: 'actorcore', label: 'ActorCore' },
  { value: 'unity', label: 'Unity' },
  { value: 'unreal', label: 'Unreal' },
  { value: 'vrm', label: 'VRM' },
];

export const modelInfo = (model: StudioModel): StudioModelInfo =>
  STUDIO_MODELS.find(m => m.value === model) ?? (STUDIO_MODELS[0] as StudioModelInfo);

export const isSmartMesh = (model: StudioModel) => modelInfo(model).mesh === 'smart';

/** The Studio model closest to a Tripo API model id. */
export function studioModelFromApi(model: string): StudioModel {
  const id = model.trim();
  if (/^p1/i.test(id)) return 'Nexus-v1.0-20260214';
  if (/^p/i.test(id)) return 'Nexus-v2.0-20260801';
  if (id.startsWith('v2')) return 'v2.5-20250123';
  if (id.startsWith('v3.0')) return 'v3.0-20250812';
  return 'v3.1-20260211';
}

/** The highest face limit the Studio MCP takes for these settings. */
export function studioMaxFaces(
  model: StudioModel,
  quad: boolean,
  geometry: TripoGeometryQuality
): number {
  if (model === 'Nexus-v1.0-20260214') return 20_000;
  if (model === 'Nexus-v2.0-20260801') return quad ? 25_000 : 50_000;
  if (quad) return 50_000;
  return model === 'v3.1-20260211' && geometry === 'detailed' ? 2_000_000 : 1_000_000;
}

/** The triangles per model a send aims at when the workspace has none set. */
const DEFAULT_BUDGET = 60_000;

/**
 * The face limit an Auto (0) send asks for, as the core works it out: Studio
 * has no adaptive (left out, HD makes a million triangles), so it is the
 * workspace's triangles per model, half of it in quads, within the model's range.
 */
export function studioBudgetFaces(settings: TripoStudioSettings, trisPerModel?: number): number {
  const budget = trisPerModel && trisPerModel > 0 ? trisPerModel : DEFAULT_BUDGET;
  const faces = settings.quad ? Math.floor(budget / 2) : budget;
  const high = studioMaxFaces(settings.model, settings.quad, settings.geometryQuality);
  return Math.min(high, Math.max(STUDIO_MIN_FACES, faces));
}

/** The faces a send asks for, in words: its own limit, or Auto's from the budget. */
const facesWords = (settings: TripoStudioSettings, trisPerModel?: number) =>
  settings.faceLimit
    ? `${formatCount(settings.faceLimit)} faces`
    : `auto polycount (${formatCount(studioBudgetFaces(settings, trisPerModel))} faces)`;

/** What each control does for a model, so the form hides or disables the rest. */
export function studioFieldRules(settings: TripoStudioSettings) {
  const { model } = settings;
  return {
    /** Detailed geometry is for HD v3.1 only. */
    geometry: model === 'v3.1-20260211',
    /** Smart Mesh P1 makes triangles only. */
    quad: model !== 'Nexus-v1.0-20260214',
    /** Symmetry is Smart Mesh P2 only. */
    symmetry: model === 'Nexus-v2.0-20260801',
    /** Size, PBR and Remove lighting need a texture. */
    textureFields: settings.texture,
    maxFaces: studioMaxFaces(model, settings.quad, settings.geometryQuality),
  };
}

/** The settings a Tripo preset maps to, as the core works them out. */
export function studioFromPreset(preset: TripoPreset, variant: PresetVariant): TripoStudioSettings {
  const model = studioModelFromApi(preset.model);
  const geometryQuality: TripoGeometryQuality =
    model === 'v3.1-20260211' ? preset.geometryQuality : 'standard';
  const fits =
    preset.faceLimit >= STUDIO_MIN_FACES &&
    preset.faceLimit <= studioMaxFaces(model, false, geometryQuality);
  const rig: StudioRigging | null =
    variant === 'character' && preset.rig
      ? {
          topology: 'biped',
          spec: preset.rigSpec,
          animations: preset.animations.slice(0, STUDIO_MAX_ANIMATIONS),
        }
      : null;
  return {
    model,
    geometryQuality,
    quad: false,
    symmetry: false,
    faceLimit: fits ? preset.faceLimit : 0,
    texture: preset.texture,
    textureQuality: preset.textureQuality,
    pbr: preset.texture && preset.pbr,
    delight: preset.texture,
    rig,
  };
}

/**
 * The settings after a change, with everything the model or the texture
 * switch rules out put back: the form only ever holds a request the core
 * accepts. A face limit of 0 stays (Auto: the send asks for the workspace
 * budget); any other is clamped to the range for the model.
 */
export function normalizeStudio(
  next: TripoStudioSettings,
  variant: PresetVariant
): TripoStudioSettings {
  const rules = studioFieldRules(next);
  const quad = rules.quad && next.quad;
  const geometryQuality: TripoGeometryQuality = rules.geometry ? next.geometryQuality : 'standard';
  const high = studioMaxFaces(next.model, quad, geometryQuality);
  const faceLimit =
    next.faceLimit <= 0
      ? 0
      : Math.min(high, Math.max(STUDIO_MIN_FACES, Math.round(next.faceLimit)));
  return {
    ...next,
    quad,
    symmetry: rules.symmetry && next.symmetry,
    geometryQuality,
    faceLimit,
    pbr: next.texture && next.pbr,
    delight: next.texture && next.delight,
    rig: variant === 'character' ? next.rig : null,
  };
}

/** The settings for a kind of asset: its own rig rule, from the saved Tripo preset. */
export function studioDefaultsFor(
  presets: Record<PresetVariant, TripoPreset>
): Record<PresetVariant, TripoStudioSettings> {
  return {
    prop: studioFromPreset(presets.prop, 'prop'),
    character: studioFromPreset(presets.character, 'character'),
  };
}

/** The rig a character starts with when its switch is turned on. */
export const DEFAULT_RIGGING: StudioRigging = { topology: 'biped', spec: 'mixamo', animations: [] };

/** Why Tripo Studio would refuse these settings, in plain words, or null. */
export function studioProblem(settings: TripoStudioSettings): string | null {
  const { model } = settings;
  const label = modelInfo(model).label;
  if (settings.quad && model === 'Nexus-v1.0-20260214')
    return 'Smart Mesh P1 makes triangles only. Turn quad off.';
  if (settings.symmetry && model !== 'Nexus-v2.0-20260801')
    return 'Only Smart Mesh P2 takes symmetry. Turn it off.';
  if (settings.geometryQuality === 'detailed' && model !== 'v3.1-20260211')
    return 'Detailed geometry is for HD Model v3.1 only.';
  if (settings.faceLimit > 0) {
    const high = studioMaxFaces(model, settings.quad, settings.geometryQuality);
    if (settings.faceLimit < STUDIO_MIN_FACES || settings.faceLimit > high) {
      const topology = settings.quad ? 'quads' : 'triangles';
      return `${label} with ${topology} takes a polycount from ${formatCount(STUDIO_MIN_FACES)} to ${formatCount(high)}, or Auto.`;
    }
  }
  const animations = settings.rig?.animations ?? [];
  if (animations.length > STUDIO_MAX_ANIMATIONS)
    return `Retarget at most ${STUDIO_MAX_ANIMATIONS} animations in one send.`;
  return null;
}

const label = <T extends string>(list: readonly { value: T; label: string }[], value: T) =>
  list.find(o => o.value === value)?.label ?? value;

/**
 * "HD Model v3.1, 50,000 faces, 2K, PBR, rig (Mixamo)": a Studio send in a
 * line. `trisPerModel` is the workspace budget an Auto polycount asks for.
 */
export function studioSettingsSummary(
  settings: TripoStudioSettings,
  trisPerModel?: number
): string {
  const { rig } = settings;
  return [
    `Tripo Studio ${modelInfo(settings.model).label}`,
    settings.geometryQuality === 'detailed' ? 'detailed geometry' : null,
    facesWords(settings, trisPerModel),
    settings.quad ? 'quads' : null,
    settings.symmetry ? 'symmetry' : null,
    settings.texture ? label(STUDIO_TEXTURE_SIZES, settings.textureQuality) : 'no texture',
    settings.texture && settings.pbr ? 'PBR' : null,
    rig ? `rig (${label(STUDIO_CONVENTIONS, rig.spec)})` : null,
  ]
    .filter(Boolean)
    .join(', ');
}

/** What a character's changes read as, for a batch row: the fields that differ. */
export function studioChangeWords(
  changes: Partial<TripoStudioSettings>,
  full: TripoStudioSettings
): string[] {
  const words: Record<string, (v: TripoStudioSettings) => string | null> = {
    model: v => modelInfo(v.model).label,
    geometryQuality: v => `${label(STUDIO_GEOMETRY, v.geometryQuality).toLowerCase()} geometry`,
    quad: v => (v.quad ? 'quads' : 'triangles'),
    symmetry: v => (v.symmetry ? 'symmetry' : 'no symmetry'),
    faceLimit: v => (v.faceLimit ? `${formatCount(v.faceLimit)} faces` : 'auto polycount'),
    texture: v => (v.texture ? 'texture' : 'no texture'),
    textureQuality: v => label(STUDIO_TEXTURE_SIZES, v.textureQuality),
    pbr: v => (v.pbr ? 'PBR' : 'no PBR'),
    delight: v => (v.delight ? 'remove lighting' : 'keep lighting'),
    rig: v =>
      v.rig
        ? `rig (${label(STUDIO_CONVENTIONS, v.rig.spec)}, ${v.rig.animations?.length ?? 0} clips)`
        : 'no rig',
  };
  return Object.keys(changes)
    .map(key => words[key]?.(full) ?? null)
    .filter((w): w is string => Boolean(w));
}

/** Studio's own word for a step: model, rig or one clip. */
export function stepLabel(step: Pick<StudioStep, 'kind' | 'motion'>): string {
  if (step.kind === 'model') return 'Model';
  if (step.kind === 'rig') return 'Rig';
  const name = step.motion?.split(':').pop();
  return name ? `Animation: ${name}` : 'Animation';
}
