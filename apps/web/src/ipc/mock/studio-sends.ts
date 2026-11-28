/** What the fake provider backend does for Tripo Studio sends and for cancel words. */
import type {
  BatchItem,
  BatchRequest,
  CancelMode,
  ProviderJob,
  TripoStudioSettings,
} from '../client';

/** A Studio send in mock mode: no agent listens, so it waits until one claims it. */
export const WAITING_FOR_AGENT: Pick<ProviderJob, 'state' | 'message' | 'cancel'> = {
  state: 'waiting-for-agent',
  message: 'Waiting for an agent',
  cancel: 'free',
};

/** The Studio settings of one batch asset: its own, else its kind's. */
export function itemStudio(req: BatchRequest, item: BatchItem): TripoStudioSettings | null {
  if (req.provider !== 'tripo-studio') return null;
  const kind = item.variant === 'character' ? req.tripoStudioCharacter : req.tripoStudioProp;
  return item.tripoStudio ?? kind ?? null;
}

/** What a cancelled send says it did, by how it could be cancelled. */
export function cancelMessage(cancel: CancelMode): string {
  if (cancel === 'agent') return 'Cancelled. The agent stops its Tripo task on its next report.';
  if (cancel === 'stop-waiting') return 'Stopped waiting for this model.';
  if (cancel === 'provider') return 'Cancelled before Meshy started it. Meshy refunds the credits.';
  return 'Cancelled. Nothing was spent.';
}
