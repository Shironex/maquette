import type { Provider, ProviderId } from '@/ipc/client';

/** True for a provider that sends with a saved API key: Tripo or Meshy. */
export function needsKey(provider: Provider): provider is ProviderId {
  return provider === 'tripo' || provider === 'meshy';
}

/** The service whose presets a send uses: By hand's own, else the provider's. */
export function serviceOf(provider: Provider, byHand: ProviderId): ProviderId {
  if (provider === 'by-hand') return byHand;
  return provider === 'tripo-studio' ? 'tripo' : provider;
}
