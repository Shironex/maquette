import { HelpMark, cn } from '@maquette/ui';
import { estimateText } from '@/state/credits';

export interface CostEstimateProps {
  /** Credits from the price lists; null shows nothing. */
  credits: number | null;
  /** A Tripo Studio send: paid from the subscription, with no balance to check against. */
  studio?: boolean;
  className?: string;
}

/** "About 30 credits" with a mark that says where the number comes from. */
export default function CostEstimate({ credits, studio = false, className }: CostEstimateProps) {
  const text = estimateText(credits);
  if (!text) return null;
  return (
    <span
      className={cn(
        'inline-flex items-center gap-1.5 text-meta text-fg-dim tabular-nums',
        className
      )}
    >
      <span className="font-medium text-fg">{studio ? `${text}, Studio subscription` : text}</span>
      <HelpMark
        label="About this estimate"
        tip={
          studio
            ? "From Tripo's reference table for these settings, paid from your Tripo Studio subscription, not the API balance. Studio shows no balance, so the agent's reported figure replaces this once it has one."
            : "From the provider's published price list for these settings. The provider reports what the task really cost once it finishes, and the Credits view keeps both."
        }
      />
    </span>
  );
}
