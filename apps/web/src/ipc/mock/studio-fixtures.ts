/**
 * `?studio=states`: a Tripo Studio send in every state an agent leaves it
 * in, one per asset, for the Board cards, the Sends sheet and the status
 * bar: waiting for an agent, running at each phase (upload, generate,
 * rig, animate), failed with the agent's reason, cancelled, and in the
 * Inbox. The agent is fake; nothing here moves on its own.
 */
import type {
  AgentRun,
  AssetStatus,
  PresetVariant,
  ProviderJob,
  StudioStep,
  TripoStudioSettings,
  WorkspaceConfig,
} from '../client';
import { studioFromPreset } from '@/state/studio-send';
import type { JobPartial } from './job-factory';

const MIN = 60_000;

type StepSpec = Pick<StudioStep, 'kind' | 'status'> &
  Partial<Pick<StudioStep, 'motion' | 'credits' | 'progress'>>;

/** The assets these sends are for, and how their Board cards read. */
export const STUDIO_ASSET_STATUS: Record<string, AssetStatus> = {
  'guardian-statues': 'queued',
  'veil-gate': 'running',
  'rune-obelisk': 'running',
  'frozen-angel': 'running',
  elsheria: 'running',
  'crystal-lantern': 'failed',
  'observatory-arch': 'queued',
  'academy-landing': 'review',
};

export function studioJobs(
  base: (partial: JobPartial) => ProviderJob,
  config: () => WorkspaceConfig,
  now: number
): ProviderJob[] {
  const presets = config().providers;
  const settings = (variant: PresetVariant, rig = false): TripoStudioSettings => {
    const own = studioFromPreset(presets.tripo[variant], variant);
    if (variant === 'prop') return own;
    return {
      ...own,
      rig: rig
        ? { topology: 'biped', spec: 'mixamo', animations: ['preset:idle', 'preset:walk'] }
        : null,
    };
  };

  const stepsOf = (id: string, specs: StepSpec[]): StudioStep[] =>
    specs.map(spec => {
      const name = spec.kind === 'retarget' ? `retarget-${spec.motion ?? 'clip'}` : spec.kind;
      return {
        kind: spec.kind,
        motion: spec.motion ?? null,
        key: `maq-frostveil-${id}-${name}`,
        taskId: `studio-${id}-${name}`,
        status: spec.status,
        modelId: spec.status === 'success' ? `model-${id}-${name}` : null,
        credits: spec.credits ?? null,
        progress: spec.progress ?? null,
        updatedAtMs: now - 30_000,
      };
    });

  const run = (steps: StudioStep[], claimedMinAgo = 3): AgentRun => ({
    claimed: true,
    claimedAtMs: now - claimedMinAgo * MIN,
    lastReportMs: now - 20_000,
    steps,
  });

  const send = (
    partial: Omit<JobPartial, 'provider'> & { settings: TripoStudioSettings; asked?: number }
  ): ProviderJob => {
    const { settings: studio, asked = 4, ...rest } = partial;
    const job = base({
      variant: studio.rig ? 'character' : 'prop',
      tripoStudio: studio,
      createdAtMs: now - asked * MIN,
      cancel: 'agent',
      agent: null,
      ...rest,
      provider: 'tripo-studio',
    });
    return { ...job, estimate: job.estimate ?? null };
  };

  const model = (status: StepSpec['status'], extra: Partial<StepSpec> = {}): StepSpec => ({
    kind: 'model',
    status,
    ...extra,
  });

  return [
    send({
      id: 'guardian-statues-3',
      asset: 'guardian-statues',
      assetName: 'Guardian statues',
      images: ['refs/guardian_statues_front.png'],
      settings: settings('prop'),
      state: 'waiting-for-agent',
      message: 'Waiting for an agent',
      cancel: 'free',
      asked: 4,
    }),
    send({
      id: 'veil-gate-2',
      asset: 'veil-gate',
      assetName: 'Veil gate',
      images: ['refs/veil_gate_front.png'],
      settings: settings('prop'),
      state: 'running',
      phase: 'generate',
      progress: 0.46,
      startedAtMs: now - 3 * MIN,
      asked: 0.5,
      agent: run(stepsOf('veil-gate-2', [model('running', { progress: 0.46 })])),
    }),
    send({
      id: 'rune-obelisk-3',
      asset: 'rune-obelisk',
      assetName: 'Rune obelisk',
      images: ['refs/rune_obelisk_front.png'],
      settings: settings('prop'),
      state: 'running',
      phase: 'upload',
      progress: 0,
      startedAtMs: now - MIN,
      asked: 6,
      agent: run(stepsOf('rune-obelisk-3', []), 1),
    }),
    send({
      id: 'frozen-angel-1',
      asset: 'frozen-angel',
      assetName: 'Frozen angel',
      images: ['refs/guardian_statues_front.png'],
      settings: settings('character', true),
      state: 'running',
      phase: 'rig',
      progress: 0.4,
      startedAtMs: now - 5 * MIN,
      asked: 9,
      agent: run(
        stepsOf('frozen-angel-1', [
          model('success', { credits: 25 }),
          { kind: 'rig', status: 'running', progress: 0.4 },
        ]),
        5
      ),
    }),
    send({
      id: 'elsheria-4',
      asset: 'elsheria',
      assetName: 'Elsheria',
      images: ['refs/elsheria-model.png'],
      settings: settings('character', true),
      state: 'running',
      phase: 'animate',
      progress: 0.66,
      startedAtMs: now - 8 * MIN,
      asked: 12,
      agent: run(
        stepsOf('elsheria-4', [
          model('success', { credits: 25 }),
          { kind: 'rig', status: 'success', credits: 20 },
          { kind: 'retarget', motion: 'preset:idle', status: 'success', credits: 0 },
          { kind: 'retarget', motion: 'preset:walk', status: 'running', progress: 0.3 },
        ]),
        8
      ),
    }),
    send({
      id: 'crystal-lantern-3',
      asset: 'crystal-lantern',
      assetName: 'Crystal lantern',
      images: ['refs/guardian_statues_front.png'],
      settings: settings('prop'),
      state: 'failed',
      phase: 'generate',
      startedAtMs: now - 20 * MIN,
      finishedAtMs: now - 17 * MIN,
      message:
        'Tripo Studio refused the image: no clear subject. The agent stopped before a task was made, so nothing was spent.',
      cancel: 'none',
      asked: 22,
      agent: {
        claimed: false,
        claimedAtMs: now - 20 * MIN,
        lastReportMs: now - 17 * MIN,
        steps: stepsOf('crystal-lantern-3', [model('failed')]),
      },
    }),
    send({
      id: 'observatory-arch-4',
      asset: 'observatory-arch',
      assetName: 'Observatory arch',
      images: ['refs/veil_gate_front.png'],
      settings: settings('prop'),
      state: 'cancelled',
      startedAtMs: now - 45 * MIN,
      finishedAtMs: now - 41 * MIN,
      message: 'Cancelled. The agent stopped the Tripo task on its next report.',
      cancel: 'none',
      asked: 47,
      agent: {
        claimed: false,
        claimedAtMs: now - 45 * MIN,
        lastReportMs: now - 41 * MIN,
        steps: stepsOf('observatory-arch-4', [model('cancelled', { credits: 15 })]),
      },
    }),
    send({
      id: 'academy-landing-1',
      asset: 'academy-landing',
      assetName: 'Academy landing',
      images: ['refs/guardian_statues_front.png'],
      settings: settings('prop'),
      state: 'inbox',
      progress: 1,
      credits: 35,
      startedAtMs: now - 70 * MIN,
      finishedAtMs: now - 63 * MIN,
      inboxFile: 'academy-landing-1.glb',
      message: null,
      cancel: 'none',
      asked: 74,
      agent: {
        claimed: false,
        claimedAtMs: now - 70 * MIN,
        lastReportMs: now - 63 * MIN,
        steps: stepsOf('academy-landing-1', [model('success', { credits: 35 })]),
      },
    }),
  ];
}
