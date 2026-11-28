import { useAgentsStore } from '@/state/use-agents-store';

/** True once the app knows its MCP server is off, so no agent can reach it. */
export function useAgentServerOff(): boolean {
  return useAgentsStore(s => (s.status ? !s.status.running : false));
}
