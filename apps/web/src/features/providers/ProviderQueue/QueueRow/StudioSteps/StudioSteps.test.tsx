import { render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { AgentRun, StudioStep } from '@/ipc/client';
import { StudioSteps, holderLine } from '.';

const NOW = 1_800_000_000_000;

const step = (patch: Partial<StudioStep>): StudioStep => ({
  kind: 'model',
  motion: null,
  key: 'k1',
  taskId: 't1',
  status: 'running',
  modelId: null,
  credits: null,
  progress: null,
  updatedAtMs: NOW,
  ...patch,
});

const run = (patch: Partial<AgentRun>): AgentRun => ({
  claimed: true,
  claimedAtMs: NOW - 120_000,
  lastReportMs: NOW - 5_000,
  steps: [],
  ...patch,
});

describe('the Tripo Studio step list', () => {
  it('says who holds the send and how long ago the agent last reported', () => {
    expect(holderLine(run({}), NOW)).toBe('Held by an agent, last report 5s ago');
    expect(holderLine(run({ lastReportMs: null }), NOW)).toBe(
      'Held by an agent, last report 2m 0s ago'
    );
    expect(holderLine(run({ claimed: false }), NOW)).toBeNull();
  });

  it('lists each task with its status, progress and credits', () => {
    render(
      <StudioSteps
        now={NOW}
        agent={run({
          steps: [
            step({ status: 'success', credits: 25 }),
            step({ key: 'k2', kind: 'rig', status: 'running', progress: 0.4 }),
            step({
              key: 'k3',
              kind: 'retarget',
              motion: 'preset:biped:walk',
              status: 'failed',
            }),
            step({ key: 'k4', kind: 'retarget', motion: 'preset:idle', status: 'cancelled' }),
          ],
        })}
      />
    );
    const items = within(screen.getByRole('list', { name: 'Studio tasks' })).getAllByRole(
      'listitem'
    );
    expect(items.map(li => li.textContent)).toEqual([
      'ModelDone25 credits',
      'RigRunning40%',
      'Animation: walkFailed',
      'Animation: idleCancelled',
    ]);
  });

  it('leaves out a step percent that repeats the send percent', () => {
    render(
      <StudioSteps
        now={NOW}
        shown={40}
        agent={run({ steps: [step({ kind: 'rig', progress: 0.4 })] })}
      />
    );
    expect(screen.getByRole('listitem')).toHaveTextContent(/^RigRunning$/);
  });

  it('shows nothing before an agent holds the send or has reported a task', () => {
    const { container } = render(<StudioSteps now={NOW} agent={run({ claimed: false })} />);
    expect(container).toBeEmptyDOMElement();
  });
});
