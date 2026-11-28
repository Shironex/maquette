import { useState } from 'react';
import type { TripoStudioSettings } from '@/ipc/client';

/** The settings held as a form holds them, for a test to change one field at a time. */
export function useHeldSettings(start: TripoStudioSettings) {
  return useState(start);
}
