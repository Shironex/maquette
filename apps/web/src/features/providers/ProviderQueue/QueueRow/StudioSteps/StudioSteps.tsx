/**
 * What an agent has done of a Tripo Studio send: one line per Studio task
 * (the model, the rig, each clip) with its status, and who holds the send.
 */
import { Icon, type IconName } from '@maquette/ui';
import type { AgentRun, StudioTaskStatus } from '@/ipc/client';
import { formatCredits } from '@/state/credits';
import { formatElapsed, percentOf } from '@/state/providers';
import { stepLabel } from '@/state/studio-send';

export interface StudioStepsProps {
  agent: AgentRun;
  now: number;
  /** The send's own percent: a step that reads the same says nothing new. */
  shown?: number | null | undefined;
}

const STATUS: Record<StudioTaskStatus, { icon: IconName; word: string; tone: string }> = {
  running: { icon: 'circle-notch', word: 'Running', tone: 'text-fg-dim' },
  success: { icon: 'check-circle', word: 'Done', tone: 'text-sage' },
  failed: { icon: 'warning-circle', word: 'Failed', tone: 'text-danger' },
  cancelled: { icon: 'x-circle', word: 'Cancelled', tone: 'text-fg-mute' },
};

/** "Held by an agent, last report 2m 5s ago", or null when no agent holds it. */
export function holderLine(agent: AgentRun, now: number): string | null {
  if (!agent.claimed) return null;
  const last = agent.lastReportMs ?? agent.claimedAtMs;
  return last
    ? `Held by an agent, last report ${formatElapsed(Math.max(0, now - last))} ago`
    : 'Held by an agent';
}

export default function StudioSteps({ agent, now, shown }: StudioStepsProps) {
  const holder = holderLine(agent, now);
  if (agent.steps.length === 0 && !holder) return null;
  const rows = agent.steps.map(step => {
    const look = STATUS[step.status];
    const note = [
      step.status === 'running' && step.progress && percentOf(step.progress) !== shown
        ? `${percentOf(step.progress)}%`
        : null,
      step.credits ? `${formatCredits(step.credits)} credits` : null,
    ]
      .filter(Boolean)
      .join(', ');
    return (
      <li key={step.key} className="flex items-center gap-2 text-meta">
        <Icon
          name={look.icon}
          size={12}
          spin={step.status === 'running'}
          className={`flex-none ${look.tone}`}
        />
        <span className="min-w-0 flex-1 truncate text-fg-dim">{stepLabel(step)}</span>
        <span className={`flex-none ${look.tone}`}>{look.word}</span>
        {note ? (
          <span className="flex-none font-mono text-meta text-fg-mute tabular-nums">{note}</span>
        ) : null}
      </li>
    );
  });
  return (
    <div className="mt-0.5 flex flex-col gap-1">
      {holder ? <p className="text-meta text-fg-mute">{holder}</p> : null}
      {rows.length > 0 ? (
        <ul aria-label="Studio tasks" className="m-0 flex list-none flex-col gap-1 p-0">
          {rows}
        </ul>
      ) : null}
    </div>
  );
}
