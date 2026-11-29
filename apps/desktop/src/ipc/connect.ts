import { detectHost } from '@/lib/platform';
import type { Connection } from './client';
import { createMockConnection } from './mock';
import { createTauriConnection } from './tauri';

/**
 * Picks the implementation behind the IPC seam: the desktop shell's real background service
 * inside Tauri, and the mock in a browser (development and tests).
 */
export function connect(): Connection {
  if (detectHost() === 'tauri') return createTauriConnection();
  const { client, host } = createMockConnection();
  return { client, host };
}
