/**
 * Sending several assets at once: the Board selection, the batch draft
 * and request, and the By hand checklist and Downloads matches.
 */
import type {
  BatchOptions,
  BatchRequest,
  DownloadsScan,
  KeyStatus,
  MeshyPreset,
  PresetVariant,
  Provider,
  ProviderId,
  ModelOption,
  StudioSettings,
  TripoPreset,
  TripoStudioSettings,
} from '@/ipc/client';
import {
  meshyChanges,
  meshyProblem,
  meshySummary,
  tripoChanges,
  tripoProblem,
  tripoSummary,
} from './provider-presets';
import { PROVIDER_LABEL, SERVICE_LABEL, needsKey, promptFor, promptProblem } from './providers';
import { studioChanges, studioDefaults, studioSummary } from './studio';
import {
  normalizeStudio,
  studioChangeWords,
  studioDefaultsFor,
  studioProblem,
  studioSettingsSummary,
} from './studio-send';

/** The most assets one batch takes; the core says the same. */
export const MAX_BATCH = 24;

/**
 * The selection after a click on a card's select box. With `range` (Shift
 * held) every card between the last clicked one and this one follows it.
 */
export function nextSelection(
  selected: readonly string[],
  order: readonly string[],
  id: string,
  on: boolean,
  range: boolean,
  anchor: string | null
): string[] {
  const from = anchor ? order.indexOf(anchor) : -1;
  const to = order.indexOf(id);
  const span =
    range && from >= 0 && to >= 0 ? order.slice(Math.min(from, to), Math.max(from, to) + 1) : [id];
  const next = new Set(selected);
  for (const item of span) {
    if (on) next.add(item);
    else next.delete(item);
  }
  // Keep the Board's order, so the batch lists the cards as they stand.
  return order.filter(item => next.has(item));
}

export interface BatchItemDraft {
  asset: string;
  name: string;
  variant: PresetVariant;
  images: string[];
  thumbnail: string | null;
  /**
   * Only the fields this asset changed, over the batch preset of its kind.
   * Empty means it follows the batch, so a later edit of the batch settings
   * still reaches every field it did not change.
   */
  tripo: Partial<TripoPreset>;
  meshy: Partial<MeshyPreset>;
  /** By hand on Tripo: the Studio tab or rig this asset changes. */
  studio: Partial<StudioSettings>;
  /** Tripo Studio (agent): the fields this asset changes. */
  tripoStudio: Partial<TripoStudioSettings>;
  /** Meshy only: text that guides this asset's texture. */
  prompt?: string;
  /** A redo from the Inbox: the earlier send of this asset. */
  redoOf?: string;
}

export interface BatchDraft {
  provider: Provider;
  service: ProviderId;
  items: BatchItemDraft[];
  tripo: Record<PresetVariant, TripoPreset>;
  meshy: Record<PresetVariant, MeshyPreset>;
  /** By hand on Tripo: the Studio tab and rig per kind. */
  studio: Record<PresetVariant, StudioSettings>;
  /** Tripo Studio (agent): the settings per kind. */
  tripoStudio: Record<PresetVariant, TripoStudioSettings>;
}

/** The Studio settings of each kind, from its preset. */
export function studioFor(tripo: Record<PresetVariant, TripoPreset>) {
  return {
    prop: studioDefaults(tripo.prop, 'prop'),
    character: studioDefaults(tripo.character, 'character'),
  };
}

/** True for a By hand batch on Tripo, the one that takes Studio settings. */
export function studioBatch(draft: Pick<BatchDraft, 'provider' | 'service'>): boolean {
  return draft.provider === 'by-hand' && draft.service === 'tripo';
}

/** True for a Tripo Studio (agent) batch. */
export function agentBatch(draft: Pick<BatchDraft, 'provider'>): boolean {
  return draft.provider === 'tripo-studio';
}

/** A draft from the batch options and the saved presets. */
export function batchDraft(
  options: BatchOptions,
  tripo: Record<PresetVariant, TripoPreset>,
  meshy: Record<PresetVariant, MeshyPreset>,
  provider: Provider = 'by-hand'
): BatchDraft {
  return {
    provider,
    service: provider === 'meshy' ? 'meshy' : 'tripo',
    items: options.items.map(item => ({
      asset: item.asset.id,
      name: item.asset.name,
      variant: item.variant,
      images: item.suggested.slice(0, 4),
      thumbnail: item.asset.thumbnail,
      tripo: {},
      meshy: {},
      studio: {},
      tripoStudio: {},
    })),
    tripo: structuredClone(tripo),
    meshy: structuredClone(meshy),
    studio: studioFor(tripo),
    tripoStudio: studioDefaultsFor(tripo),
  };
}

/** The presets the items use, props first. */
export function variantsUsed(draft: Pick<BatchDraft, 'items'>): PresetVariant[] {
  const used = new Set(draft.items.map(i => i.variant));
  return (['prop', 'character'] as const).filter(v => used.has(v));
}

/** The fields of `next` that differ from `base`. */
export function presetChanges<T extends object>(base: T, next: T): Partial<T> {
  const out: Partial<T> = {};
  for (const key of Object.keys(base) as (keyof T)[]) {
    if (JSON.stringify(base[key]) !== JSON.stringify(next[key])) out[key] = next[key];
  }
  return out;
}

/** The Tripo preset one asset sends with: its changes over the batch preset. */
export function itemTripo(draft: BatchDraft, item: BatchItemDraft): TripoPreset {
  return { ...draft.tripo[item.variant], ...item.tripo };
}

export function itemMeshy(draft: BatchDraft, item: BatchItemDraft): MeshyPreset {
  return { ...draft.meshy[item.variant], ...item.meshy };
}

/** The Studio tab and rig one asset goes with. */
export function itemStudio(draft: BatchDraft, item: BatchItemDraft): StudioSettings {
  return { ...draft.studio[item.variant], ...item.studio };
}

/** The Tripo Studio settings one asset goes with, held to Studio's rules for its kind. */
export function itemTripoStudio(draft: BatchDraft, item: BatchItemDraft): TripoStudioSettings {
  return normalizeStudio({ ...draft.tripoStudio[item.variant], ...item.tripoStudio }, item.variant);
}

/** What an asset changes of the batch's Studio settings once the rules of its model are applied. */
function studioChangesOf(draft: BatchDraft, item: BatchItemDraft): Partial<TripoStudioSettings> {
  const base = normalizeStudio(draft.tripoStudio[item.variant], item.variant);
  return presetChanges(base, itemTripoStudio(draft, item));
}

/**
 * The fields an asset really changes: the stored ones that still differ
 * from the batch preset. A field the batch has since moved to the same
 * value no longer counts.
 */
export function itemChanges<T extends object>(base: T, stored: Partial<T>): Partial<T> {
  return presetChanges(base, { ...base, ...stored });
}

/** The fields the asset changes for the draft's service. */
function itemOwn(draft: BatchDraft, item: BatchItemDraft): string[] {
  // The Studio fields stand in for the Tripo preset ones, which this send does not show.
  if (agentBatch(draft)) {
    return Object.keys(studioChangesOf(draft, item));
  }
  if (draft.service !== 'tripo')
    return Object.keys(itemChanges(draft.meshy[item.variant], item.meshy));
  const studio = studioBatch(draft) ? itemChanges(draft.studio[item.variant], item.studio) : {};
  return [
    ...Object.keys(itemChanges(draft.tripo[item.variant], item.tripo)),
    ...Object.keys(studio).map(k => `studio.${k}`),
  ];
}

/** The draft with every stored override that now equals its batch preset dropped. */
export function pruneItems(draft: BatchDraft): BatchDraft {
  return {
    ...draft,
    items: draft.items.map(item => ({
      ...item,
      tripo: itemChanges(draft.tripo[item.variant], item.tripo),
      meshy: itemChanges(draft.meshy[item.variant], item.meshy),
      studio: itemChanges(draft.studio[item.variant], item.studio),
      tripoStudio: itemChanges(draft.tripoStudio[item.variant], item.tripoStudio),
    })),
  };
}

/** True when the asset changes at least one setting of its own. */
export function isCustom(draft: BatchDraft, item: BatchItemDraft): boolean {
  return itemOwn(draft, item).length > 0;
}

/** "12,000 faces, no PBR": what an asset changes from the batch. */
export function itemDiff(
  draft: BatchDraft,
  item: BatchItemDraft,
  catalog: Pick<Catalog, 'tripoModels' | 'meshyModels'>
): string {
  if (agentBatch(draft)) {
    return studioChangeWords(studioChangesOf(draft, item), itemTripoStudio(draft, item)).join(', ');
  }
  const studio = studioBatch(draft)
    ? studioChanges(itemChanges(draft.studio[item.variant], item.studio))
    : [];
  const changes =
    draft.service === 'tripo'
      ? tripoChanges(
          itemChanges(draft.tripo[item.variant], item.tripo),
          itemTripo(draft, item),
          catalog.tripoModels
        )
      : meshyChanges(
          itemChanges(draft.meshy[item.variant], item.meshy),
          itemMeshy(draft, item),
          catalog.meshyModels
        );
  return [...studio, ...changes].join(', ');
}

type Catalog = { tripoModels: readonly ModelOption[]; meshyModels: readonly ModelOption[] };

/** The first preset problem among the batch's presets and the assets' own. */
export function batchProblem(draft: BatchDraft, catalog: Catalog): string | null {
  const tripo = draft.service === 'tripo';
  for (const item of draft.items) {
    const custom = isCustom(draft, item);
    const problem = agentBatch(draft)
      ? studioProblem(itemTripoStudio(draft, item))
      : tripo
        ? tripoProblem(itemTripo(draft, item), catalog.tripoModels)
        : meshyProblem(itemMeshy(draft, item), catalog.meshyModels);
    if (problem) return custom ? `${item.name}: ${problem}` : problem;
    const prompt = promptProblem(draft.service, item.prompt);
    if (prompt) return `${item.name}: ${prompt}`;
  }
  return null;
}

/**
 * The settings lines of a batch: one per kind with assets that follow the
 * batch, then one per customised asset with just what it changes.
 */
export function batchLines(draft: BatchDraft, catalog: Catalog, trisPerModel?: number): string[] {
  const label = { prop: 'Props', character: 'Characters' } as const;
  const kinds = variantsUsed({
    items: draft.items.filter(i => !isCustom(draft, i)),
  }).map(
    v =>
      `${label[v]}: ${
        agentBatch(draft)
          ? studioSettingsSummary(draft.tripoStudio[v], trisPerModel)
          : studioBatch(draft)
            ? studioSummary(draft.tripo[v], draft.studio[v], catalog.tripoModels)
            : draft.service === 'tripo'
              ? tripoSummary(draft.tripo[v], catalog.tripoModels)
              : meshySummary(draft.meshy[v], catalog.meshyModels)
      }`
  );
  const own = draft.items
    .filter(i => isCustom(draft, i))
    .map(i => `${i.name}: ${itemDiff(draft, i, catalog)}`);
  return [...kinds, ...own];
}

export function batchRequest(project: string, draft: BatchDraft): BatchRequest {
  const used = variantsUsed(draft);
  const tripo = draft.service === 'tripo';
  const agent = agentBatch(draft);
  const pick = <T>(on: boolean, variant: PresetVariant, preset: T): T | null =>
    on && used.includes(variant) ? preset : null;
  return {
    project,
    provider: draft.provider,
    service: draft.service,
    items: draft.items.map(i => {
      const own = isCustom(draft, i);
      return {
        asset: i.asset,
        variant: i.variant,
        images: i.images,
        tripo: own && tripo ? itemTripo(draft, i) : null,
        meshy: own && !tripo ? itemMeshy(draft, i) : null,
        prompt: promptFor(draft.service, i.prompt),
        redoOf: i.redoOf ?? null,
        studio: studioBatch(draft) ? itemStudio(draft, i) : null,
        tripoStudio: own && agent ? itemTripoStudio(draft, i) : null,
      };
    }),
    tripoProp: pick(tripo, 'prop', draft.tripo.prop),
    tripoCharacter: pick(tripo, 'character', draft.tripo.character),
    meshyProp: pick(!tripo, 'prop', draft.meshy.prop),
    meshyCharacter: pick(!tripo, 'character', draft.meshy.character),
    tripoStudioProp: pick(agent, 'prop', normalizeStudio(draft.tripoStudio.prop, 'prop')),
    tripoStudioCharacter: pick(
      agent,
      'character',
      normalizeStudio(draft.tripoStudio.character, 'character')
    ),
  };
}

/** Why the batch cannot go yet, or null. */
export function batchBlocker(
  draft: BatchDraft,
  keys: readonly KeyStatus[],
  problem: string | null
): string | null {
  if (draft.items.length === 0) return 'Select at least one asset.';
  if (draft.items.length > MAX_BATCH) return `A batch takes at most ${MAX_BATCH} assets.`;
  const bare = draft.items.find(i => i.images.length === 0);
  if (bare) return `${bare.name} has no refs yet. Send a pick to Refs first.`;
  if (needsKey(draft.provider) && !keys.find(k => k.service === draft.provider)?.saved)
    return `Add a ${PROVIDER_LABEL[draft.provider]} API key in Settings > 3D providers first.`;
  return problem;
}

const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** "6 models · 5 props, 1 character · By hand, Tripo settings". */
export function batchSummary(draft: BatchDraft): string {
  const props = draft.items.filter(i => i.variant === 'prop').length;
  const characters = draft.items.length - props;
  const kinds = [
    props ? count(props, 'prop') : null,
    characters ? count(characters, 'character') : null,
  ]
    .filter(Boolean)
    .join(', ');
  const where =
    draft.provider === 'by-hand'
      ? `By hand, ${SERVICE_LABEL[draft.service]} settings`
      : PROVIDER_LABEL[draft.provider];
  return [count(draft.items.length, 'model'), kinds, where].filter(Boolean).join(' · ');
}

/** The footer button: "Write 6 handoff folders", "Send 6 to Tripo". */
export function batchLabel(draft: BatchDraft): string {
  const n = draft.items.length;
  return draft.provider === 'by-hand'
    ? `Write ${count(n, 'handoff folder')}`
    : `Send ${n} to ${PROVIDER_LABEL[draft.provider]}`;
}

export * from './checklist';

/** The first match for every file of a scan: its own, or none. */
export function initialMatches(scan: DownloadsScan): Record<string, string | null> {
  const out: Record<string, string | null> = {};
  for (const file of scan.files) out[file.path] = file.job;
  return out;
}
