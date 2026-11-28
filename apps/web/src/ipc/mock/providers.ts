/**
 * Fake Send to 3D for mock mode: no network, no keychain. The configured
 * scenarios open with a Tripo job generating, a By hand send waiting for
 * its model and a Meshy job that ran out of credits; `?agents=active`
 * adds a send an agent asked for, waiting for approval (`?agents=batch`:
 * three of them under one approval). `?handoff=batch` adds the veil gate
 * objects, handed off by hand in one batch and back in mixed states. New
 * sends move along on timers and land in the Inbox.
 */
import type {
  Asset,
  AssetStatus,
  BatchItemOptions,
  BatchOptions,
  BatchRequest,
  BatchSent,
  ProjectManifest,
  ProviderEvent,
  ProviderId,
  ProviderJob,
  RefImage,
  SendOptions,
  SendRequest,
  Stage,
  StudioChoice,
  WorkspaceConfig,
} from '../client';
import { needsKey, serviceOf } from './provider-service';
import { over, studioOf } from './studio-of';
import { clock } from '@/lib/clock';
import type { Args } from './backend-options';
import { createKeyStore } from './create-key-store';
import { deniedCardBack, deniedJob } from './denied-card-back';
import { nextJobId } from './export-name';
import { handoffCard } from './handoff-card';
import { jobFactory } from './job-factory';
import { labRefs } from './lab-fixtures';
import { PROVIDER_REF_FILES, refImages, suggestedRefs } from './provider-refs';
import { seedProviders } from './seed-providers';
import { scanDownloads } from './scan-downloads';

export { PROVIDER_REF_FILES };

/** The states a send is still open in. */
const OPEN: readonly string[] = [
  'approval',
  'queued',
  'running',
  'waiting',
  'waiting-for-agent',
  'inbox',
];

/** What names one job. */
type JobRef = Pick<ProviderJob, 'project' | 'id'>;

export function createFakeProviders({
  config,
  configured,
  agentsActive,
  agentsBatch = false,
  handoff = null,
  inbox = null,
  studio = null,
  projectDir,
  project,
  saveProject,
  lab,
  emit,
  fail,
  keys,
}: {
  config: () => WorkspaceConfig;
  configured: boolean;
  agentsActive: boolean;
  /** Three agent sends wait under one approval instead of one. */
  agentsBatch?: boolean;
  /** `batch`: the veil gate objects batch. */
  handoff?: string | null;
  /** `redo`: the sends behind two inbox models. */
  inbox?: string | null;
  /** `states`: a Tripo Studio send in every state. */
  studio?: string | null;
  projectDir: (id: string) => string;
  project: (id: string) => ProjectManifest;
  saveProject: (next: ProjectManifest) => ProjectManifest;
  /** The Lab's refs and what each direction sent, so a send picks them up. */
  lab?: {
    refs: (project: string) => RefImage[];
    sentFor: (project: string, assetName: string) => string[];
  };
  emit?: (event: ProviderEvent) => void;
  fail: (code: string, message: string) => never;
  /** The services with a saved key; Tripo alone by default. */
  keys?: readonly ProviderId[];
}) {
  const now = clock.nowMs();
  const timers = new Map<string, ReturnType<typeof setInterval>>();
  const keyStore = createKeyStore(keys);
  let jobs: ProviderJob[] = [];

  const base = jobFactory(config, now);

  const handoffDir = (job: Pick<ProviderJob, 'project' | 'id'>) =>
    `${projectDir(job.project)}/handoff/${job.id}`;

  if (configured) {
    jobs = seedProviders({
      base,
      config,
      now,
      agentsActive,
      agentsBatch,
      handoff,
      inbox,
      studio,
      handoffDir,
      project,
      saveProject,
    });
  }

  /** A job is told by its project and its id: ids are numbered per project. */
  const same = (a: JobRef, b: JobRef) => a.project === b.project && a.id === b.id;
  const find = (ref: JobRef): ProviderJob =>
    jobs.find(j => same(j, ref)) ??
    fail('not-found', `Could not find the job ${ref.id} in ${ref.project}.`);

  const put = (job: ProviderJob) => {
    jobs = jobs.some(j => same(j, job)) ? jobs.map(j => (same(j, job) ? job : j)) : [...jobs, job];
    emit?.({ type: 'job', job: structuredClone(job) });
    return job;
  };

  const touch = (job: ProviderJob, status: AssetStatus) => {
    const p = project(job.project);
    const next = saveProject({
      ...p,
      assets: (p.assets ?? []).map((a: Asset) =>
        a.id === job.asset ? { ...a, stage: 'tripo' as Stage, status } : a
      ),
    });
    emit?.({ type: 'project', project: next });
  };

  /** Moves a fake API job along: upload, generate, download, Inbox. */
  const run = ({ project: of, id }: JobRef) => {
    const ref = { project: of, id };
    const key = `${of}/${id}`;
    const started = clock.nowMs();
    const first = find(ref);
    put({
      ...first,
      state: 'running',
      phase: 'upload',
      progress: 0.04,
      startedAtMs: started,
      // Meshy cancels while its task is pending; Tripo never cancels.
      cancel: first.provider === 'meshy' ? 'provider' : 'none',
    });
    touch(find(ref), 'running');
    const timer = setInterval(() => {
      const job = jobs.find(j => same(j, ref));
      if (!job || job.state !== 'running') {
        clearInterval(timer);
        timers.delete(key);
        return;
      }
      const progress = Math.min(1, (job.progress ?? 0) + 0.09);
      if (progress >= 1) {
        clearInterval(timer);
        timers.delete(key);
        put({
          ...job,
          state: 'inbox',
          phase: null,
          progress: 1,
          credits: job.split ? (job.estimate ?? null) : job.provider === 'tripo' ? 30 : 20,
          finishedAtMs: clock.nowMs(),
          inboxFile: `${job.id}.glb`,
        });
        touch(job, 'review');
        return;
      }
      const working = job.split ? 'split' : 'generate';
      put({ ...job, progress, phase: progress > 0.9 ? 'download' : working });
    }, 700);
    timers.set(key, timer);
  };

  const nextId = (of: string, asset: string) => nextJobId(jobs, of, asset);

  const assetOf = (p: ProjectManifest, assetId: string): Asset =>
    (p.assets ?? []).find(a => a.id === assetId) ??
    fail('not-found', `Could not find the asset ${assetId}.`);

  /** A new send of `asset`, By hand ones waiting for the model, API ones on their way. */
  const start = (job: ProviderJob, asked?: StudioChoice | null) => {
    job.studio = studioOf(config(), job, asked);
    if (job.provider === 'by-hand') {
      job.state = 'waiting';
      job.message = 'Waiting for your model';
      job.cancel = 'stop-waiting';
      job.handoff = handoffDir(job);
      job.card = handoffCard(job);
      put(job);
      touch(job, 'queued');
      return job;
    }
    if (job.provider === 'tripo-studio') {
      // No agent is listening in mock mode: the send waits until one claims it.
      job.state = 'waiting-for-agent';
      job.message = 'Waiting for an agent';
      job.cancel = 'free';
      put(job);
      touch(job, 'queued');
      return job;
    }
    put(job);
    touch(job, 'queued');
    setTimeout(() => run(job), 600);
    return job;
  };

  const handlers: Record<string, (args: Args) => unknown> = {
    provider_send_options: ({ project: id, asset: assetId }): SendOptions => {
      const p = project(String(id));
      const asset = assetOf(p, String(assetId));
      const images = refImages(lab?.refs(p.id) ?? labRefs());
      return {
        project: p.id,
        projectDir: projectDir(p.id),
        asset,
        images,
        suggested: suggestedRefs(lab, p, asset, images),
        variant: asset.kind === 'character' ? 'character' : 'prop',
        keys: [keyStore.status('tripo'), keyStore.status('meshy')],
        jobs: jobs.filter(j => j.project === p.id && j.asset === asset.id),
      };
    },
    provider_batch_options: ({ project: id, assets }): BatchOptions => {
      const p = project(String(id));
      const images = refImages(lab?.refs(p.id) ?? labRefs());
      const items: BatchItemOptions[] = [...new Set(assets as string[])].map(assetId => {
        const asset = assetOf(p, assetId);
        return {
          asset,
          suggested: suggestedRefs(lab, p, asset, images),
          variant: asset.kind === 'character' ? 'character' : 'prop',
        };
      });
      return {
        project: p.id,
        projectDir: projectDir(p.id),
        items,
        keys: [keyStore.status('tripo'), keyStore.status('meshy')],
      };
    },
    provider_send_batch: ({ request }): BatchSent => {
      const req = request as BatchRequest;
      const p = project(req.project);
      if (req.items.length === 0) fail('invalid', 'Pick at least one asset to send.');
      if (req.items.length > 24) fail('invalid', 'A batch takes at most 24 assets.');
      if (needsKey(req.provider) && !keyStore.has(req.provider))
        fail('invalid', `Save a ${req.provider === 'tripo' ? 'Tripo' : 'Meshy'} API key first.`);
      const service = serviceOf(req.provider, req.service);
      // Checked whole before anything is written.
      const items = req.items.map(item => {
        const asset = assetOf(p, item.asset);
        if (item.images.length === 0) fail('invalid', `${asset.name}: Pick at least one image.`);
        return { item, asset };
      });
      const batch = `batch-${clock.nowMs().toString(16)}`;
      const sent = items.map(({ item, asset }) =>
        start(
          base({
            id: nextId(p.id, asset.id),
            project: p.id,
            asset: asset.id,
            assetName: asset.name,
            provider: req.provider,
            service,
            variant: item.variant,
            images: item.images,
            tripo:
              service === 'tripo'
                ? (item.tripo ??
                  (item.variant === 'character' ? req.tripoCharacter : req.tripoProp))
                : null,
            tripoStudio:
              req.provider === 'tripo-studio'
                ? (item.tripoStudio ??
                  (item.variant === 'character' ? req.tripoStudioCharacter : req.tripoStudioProp) ??
                  null)
                : null,
            meshy:
              service === 'meshy'
                ? (item.meshy ??
                  (item.variant === 'character' ? req.meshyCharacter : req.meshyProp))
                : null,
            createdAtMs: clock.nowMs(),
            batch,
            prompt: item.prompt ?? null,
            redoOf: item.redoOf ?? null,
          }),
          over(item.studio, req.studio)
        )
      );
      return { batch, jobs: sent, failed: [] };
    },
    provider_check_downloads: ({ project: id }) => scanDownloads(jobs, id, now),
    provider_open_site: () => null,
    provider_reveal_image: () => null,
    provider_send: ({ request }) => {
      const req = request as SendRequest;
      const p = project(req.project);
      const asset = assetOf(p, req.asset);
      if (req.images.length === 0) fail('invalid', 'Pick at least one image.');
      if (needsKey(req.provider) && !keyStore.has(req.provider)) {
        fail('invalid', `Save a ${req.provider === 'tripo' ? 'Tripo' : 'Meshy'} API key first.`);
      }
      const job = base({
        id: nextId(p.id, asset.id),
        project: p.id,
        asset: asset.id,
        assetName: asset.name,
        provider: req.provider,
        service: req.service,
        variant: req.variant,
        images: req.images,
        tripo: req.service === 'tripo' ? req.tripo : null,
        meshy: req.service === 'meshy' ? req.meshy : null,
        tripoStudio: req.provider === 'tripo-studio' ? (req.tripoStudio ?? null) : null,
        createdAtMs: clock.nowMs(),
        prompt: req.prompt ?? null,
        redoOf: req.redoOf ?? null,
      });
      return start(job, req.studio);
    },
    provider_jobs: ({ project: id }) => jobs.filter(j => !id || j.project === id),
    provider_cancel: ({ project: of, id }) => {
      const job = find({ project: String(of), id: String(id) });
      if (job.cancel === 'none') {
        fail(
          'invalid',
          job.provider === 'tripo' && job.state === 'running'
            ? 'Tripo cannot cancel a task once it is sent, so this one will finish and arrive in the Inbox. The credits are spent.'
            : 'This job is already over.'
        );
      }
      const message =
        job.cancel === 'agent'
          ? 'Cancelled. The agent stops its Tripo task on its next report.'
          : job.cancel === 'stop-waiting'
            ? 'Stopped waiting for this model.'
            : job.cancel === 'provider'
              ? 'Cancelled before Meshy started it. Meshy refunds the credits.'
              : 'Cancelled. Nothing was spent.';
      const next = put({
        ...job,
        state: 'cancelled',
        finishedAtMs: clock.nowMs(),
        message,
        cancel: 'none',
      });
      touch(job, 'queued');
      return next;
    },
    provider_hand_back: ({ project: of, id, file }) => {
      const job = find({ project: String(of), id: String(id) });
      if (job.state !== 'waiting') fail('invalid', 'This send is not waiting for a model.');
      if (!/\.(glb|zip)$/i.test(String(file)))
        fail('invalid', 'That is not a GLB file, or a zip with one inside.');
      const next = put({
        ...job,
        state: 'inbox',
        finishedAtMs: clock.nowMs(),
        inboxFile: `${job.id}.glb`,
        message: null,
        cancel: 'none',
      });
      touch(job, 'review');
      return next;
    },
    provider_clear_finished: ({ project: id }) => {
      jobs = jobs.filter(j => j.project !== id || OPEN.includes(j.state));
      return jobs.filter(j => j.project === id);
    },
    provider_open_handoff: () => null,
    ...keyStore.handlers,
  };

  /** An agent's send of `of` was approved or denied in the app. */
  const decide = (of: string, jobId: string, approve: boolean) => {
    const job = jobs.find(j => same(j, { project: of, id: jobId }));
    if (!job || job.state !== 'approval') return;
    if (approve) {
      put({ ...job, state: 'queued', message: null });
      setTimeout(() => run(job), 400);
    } else {
      put(deniedJob(job, clock.nowMs()));
      // Its card goes back to Refs while it has no model, as the core does.
      const back = saveProject(deniedCardBack(project(job.project), job, jobs));
      emit?.({ type: 'project', project: back });
    }
  };

  /** Whether a send of `asset` is still open: waiting, running or in the inbox. */
  const busy = (project: string, asset: string) =>
    jobs.some(j => j.project === project && j.asset === asset && OPEN.includes(j.state));

  /** Tells the app a project changed, as the core does after a bake back. */
  const changed = (next: ProjectManifest) => emit?.({ type: 'project', project: next });
  /** A job a scenario starts with, before anyone listens. */
  const seed = (job: ProviderJob) => void (jobs = [...jobs, job]);

  return {
    handlers,
    decide,
    busy,
    jobs: () => jobs,
    hasKey: keyStore.has,
    base,
    start,
    put,
    changed,
    seed,
  };
}
