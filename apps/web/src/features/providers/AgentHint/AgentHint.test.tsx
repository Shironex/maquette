import { render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { McpStatus } from '@/ipc/client';
import { useAgentsStore } from '@/state/use-agents-store';
import { AgentHint } from '.';

afterEach(() => useAgentsStore.setState({ status: null }));

const status = (running: boolean) => ({ enabled: true, running }) as McpStatus;

describe('the agent hint', () => {
  it('names what an agent needs to pick a Studio send up', () => {
    render(<AgentHint />);
    expect(
      screen.getByText(
        'An agent with the Tripo Studio MCP and the maquette-tripo-studio-round skill picks this up.'
      )
    ).toBeInTheDocument();
  });

  it('keeps the same hint while the MCP server runs', () => {
    useAgentsStore.setState({ status: status(true) });
    render(<AgentHint />);
    expect(screen.getByText(/maquette-tripo-studio-round skill/)).toBeInTheDocument();
  });

  it('says the MCP server is off, since no agent can reach the app then', () => {
    useAgentsStore.setState({ status: status(false) });
    render(<AgentHint />);
    expect(screen.getByText(/MCP server is off, so no agent can pick this up/)).toBeInTheDocument();
  });
});
