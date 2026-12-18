import type { ProviderJob, SendOptions, SendRequest } from '@/ipc/client';
import { useAppStore } from './use-app-store';
import { promptFor, sameJob, type SendDraft } from './providers';
import { studioDefaults } from './studio';
import { studioFromPreset } from './studio-send';
import type { Panel, ProvidersStore } from './providers-store.types';

export const notify = (status: 'done' | 'failed' | 'info', title: string, detail?: string) =>
  useAppStore.getState().notify({ status, title, detail });

export function upsert(jobs: readonly ProviderJob[], job: ProviderJob): ProviderJob[] {
  const at = jobs.findIndex(j => sameJob(j, job));
  if (at < 0) return [...jobs, job];
  const next = [...jobs];
  next[at] = job;
  return next;
}

/** The queue with `job` in, when it belongs to the open project; an answer can land after a switch. */
export function foldIn(
  state: Pick<ProvidersStore, 'project' | 'jobs'>,
  job: ProviderJob
): ProviderJob[] {
  return job.project === state.project ? upsert(state.jobs, job) : state.jobs;
}

/** A draft from the saved presets, with the asset's own refs picked. */
export function draftFrom(
  options: SendOptions,
  provider: SendDraft['provider'] = 'tripo'
): SendDraft {
  const providers = useAppStore.getState().workspace?.config.providers;
  const variant = options.variant;
  const tripo = providers?.tripo[variant];
  const meshy = providers?.meshy[variant];
  if (!tripo || !meshy) throw new Error('Open a workspace first.');
  return {
    provider,
    service: provider === 'meshy' ? 'meshy' : 'tripo',
    variant,
    images: options.suggested.slice(0, 4),
    tripo: structuredClone(tripo),
    meshy: structuredClone(meshy),
    studio: studioDefaults(tripo, variant),
    tripoStudio: studioFromPreset(tripo, variant),
  };
}

/** The saved presets, both variants, for a batch. */
export function savedPresets() {
  const providers = useAppStore.getState().workspace?.config.providers;
  if (!providers) throw new Error('Open a workspace first.');
  return { tripo: providers.tripo, meshy: providers.meshy };
}

/** True for a By hand send on Tripo, the one that takes Studio settings. */
export function byHandTripo(draft: Pick<SendDraft, 'provider' | 'service'>): boolean {
  return draft.provider === 'by-hand' && draft.service === 'tripo';
}

/** The request the panel sends: only the service's own settings, and a redo's earlier send. */
export function sendRequest(
  panel: Pick<Panel, 'project' | 'asset' | 'redo'>,
  draft: SendDraft
): SendRequest {
  return {
    project: panel.project,
    asset: panel.asset,
    provider: draft.provider,
    service: draft.service,
    variant: draft.variant,
    images: draft.images,
    tripo: draft.service === 'tripo' ? draft.tripo : null,
    meshy: draft.service === 'meshy' ? draft.meshy : null,
    prompt: promptFor(draft.service, draft.prompt),
    redoOf: panel.redo?.id ?? null,
    studio: byHandTripo(draft) ? draft.studio : null,
    tripoStudio: draft.provider === 'tripo-studio' ? draft.tripoStudio : null,
  };
}
