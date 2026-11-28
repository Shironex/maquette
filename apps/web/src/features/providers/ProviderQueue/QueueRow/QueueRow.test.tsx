import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it } from 'vitest';
import { useProvidersStore } from '@/state/use-providers-store';
import { clearMocks } from '@/test/mock-ipc';
import { openProviders } from '../../openProviders';
import { QueueRow } from '.';

afterEach(() => {
  clearMocks();
  useProvidersStore.setState({ project: null, jobs: [], panel: null });
});

function row(job: Parameters<typeof QueueRow>[0]['job'], now = job.createdAtMs ?? 0) {
  render(
    <ul>
      <QueueRow job={job} now={now} />
    </ul>
  );
}

describe('a queue row', () => {
  it('warns that a running Tripo send cannot be cancelled', async () => {
    const { job } = await openProviders();
    row(job('veil-gate-1'));
    expect(
      screen.getByText(
        'Tripo cannot cancel a sent task, so this one finishes and lands in the Inbox.'
      )
    ).toBeInTheDocument();
    expect(screen.getByRole('progressbar')).toBeInTheDocument();
  });

  it('opens the settings card of a by hand send and stops waiting through the backend', async () => {
    const { job, sent } = await openProviders();
    row(job('guardian-statues-1'));
    await userEvent.click(screen.getByRole('button', { name: 'Settings card' }));
    expect(useProvidersStore.getState().panel?.handoff?.id).toBe('guardian-statues-1');
    await userEvent.click(screen.getByRole('button', { name: 'Stop waiting' }));
    expect(sent('provider_cancel')).toEqual([{ project: 'frostveil', id: 'guardian-statues-1' }]);
  });

  it('shows a send waiting for an agent and cancels it for nothing', async () => {
    const { job, sent } = await openProviders(undefined, undefined, 'states');
    row(job('guardian-statues-3'));
    expect(screen.getByText('Waiting for an agent')).toBeInTheDocument();
    expect(screen.getByText('Tripo Studio, waiting for an agent')).toBeInTheDocument();
    expect(screen.getByText(/about \d+ Studio credits/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(sent('provider_cancel')).toEqual([{ project: 'frostveil', id: 'guardian-statues-3' }]);
  });

  it('shows the step an agent is on with its tasks, and who holds the send', async () => {
    const { job } = await openProviders(undefined, undefined, 'states');
    const run = job('elsheria-4');
    row(run, (run.agent?.lastReportMs ?? 0) + 20_000);
    expect(screen.getByText('Animating 66%')).toBeInTheDocument();
    expect(screen.getByText('Running in Tripo Studio, animating')).toBeInTheDocument();
    expect(screen.getByText(/^Held by an agent, last report 20s ago$/)).toBeInTheDocument();
    const tasks = within(screen.getByRole('list', { name: 'Studio tasks' }));
    const lines = tasks.getAllByRole('listitem').map(li => li.textContent);
    expect(lines).toEqual([
      'ModelDone25 credits',
      'RigDone20 credits',
      'Animation: idleDone',
      'Animation: walkRunning30%',
    ]);
    expect(screen.getByRole('progressbar')).toBeInTheDocument();
  });

  it('stops a running send by telling the agent', async () => {
    const { job, sent } = await openProviders(undefined, undefined, 'states');
    row(job('veil-gate-2'));
    expect(screen.getByText('Generating 46%')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Stop' }));
    expect(sent('provider_cancel')).toEqual([{ project: 'frostveil', id: 'veil-gate-2' }]);
  });

  it('says the agent reason when a send failed, and what a cancel left', async () => {
    const { job } = await openProviders(undefined, undefined, 'states');
    row(job('crystal-lantern-3'));
    expect(
      screen.getByText(/Tripo Studio refused the image: no clear subject/)
    ).toBeInTheDocument();
    expect(screen.getByText('Model')).toBeInTheDocument();
    expect(screen.getByText('Failed', { selector: 'span.flex-none' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Stop' })).toBeNull();
    row(job('observatory-arch-4'));
    expect(screen.getByText(/The agent stopped the Tripo task/)).toBeInTheDocument();
  });
});
