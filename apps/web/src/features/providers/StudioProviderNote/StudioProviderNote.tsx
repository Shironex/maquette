/**
 * Settings > 3D providers: Tripo Studio (agent) next to the key rows. It
 * has nothing to set here: no key, no balance call. An agent with the
 * Tripo Studio MCP does the work and the Studio credits come out of the
 * subscription.
 */
import { Icon, Tooltip } from '@maquette/ui';

export default function StudioProviderNote() {
  return (
    <section
      aria-label="Tripo Studio (agent)"
      className="flex items-start gap-3 rounded-card border border-line bg-raised px-3 py-2.5"
    >
      <Icon name="robot" size={16} className="mt-0.5 flex-none text-fg-dim" />
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <div className="flex items-center gap-2">
          <span className="font-semibold">Tripo Studio (agent)</span>
          <Tooltip
            label="No key to save here"
            detail="The Tripo Studio MCP signs in through the agent, not through Maquette"
          >
            <span className="rounded-control border border-line-strong bg-app px-1.5 text-[11px] font-medium text-fg-dim">
              No key needed
            </span>
          </Tooltip>
        </div>
        <p className="text-meta text-fg-mute">
          Runs through an agent that has the Tripo Studio MCP, and spends your Tripo Studio
          subscription credits. Maquette keeps the queue, the credits and the checks; there is no
          balance to read. Pick it in Send to 3D.
        </p>
      </div>
    </section>
  );
}
