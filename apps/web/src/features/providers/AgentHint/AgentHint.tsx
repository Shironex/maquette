/**
 * One line on who picks a Tripo Studio send up. The app does not see which
 * agent sessions are connected, only whether its own MCP server is on, so
 * this says the server is off when it is and otherwise names what the agent
 * needs.
 */
import { Icon, cn } from '@maquette/ui';
import { useAgentServerOff } from './AgentHint.hooks';

export interface AgentHintProps {
  className?: string;
}

export default function AgentHint({ className }: AgentHintProps) {
  const off = useAgentServerOff();
  return (
    <p
      className={cn(
        'flex items-start gap-1.5 text-meta',
        off ? 'text-amber' : 'text-fg-mute',
        className
      )}
    >
      <Icon name={off ? 'warning' : 'robot'} size={12} className="mt-[3px] flex-none" />
      <span>
        {off
          ? "Maquette's MCP server is off, so no agent can pick this up. Turn it on in Settings > Agents."
          : 'An agent with the Tripo Studio MCP and the maquette-tripo-studio-round skill picks this up.'}
      </span>
    </p>
  );
}
