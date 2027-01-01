// What keeps one of a folder's conversations from starting, and whether it keeps back others too.
import { refusedEngine } from '@/features/engines/engineRefusal';
import type { ApiError, ErrorCode, Provider } from '@/ipc/types';

export interface Refusal {
  error: ApiError;
  /** Whose it keeps back while the folder's others go on; left out, it keeps back all. */
  agent?: Provider;
}

/** Errors that keep every other conversation of the account from starting too. */
const OF_ALL: readonly ErrorCode[] = ['chat_limit_reached', 'disconnected'];
/** Those that keep back each one with the same agent, as Claude's sign-in does. */
const OF_ITS_AGENT: readonly ErrorCode[] = [
  'codex_not_installed',
  'codex_settings_broken',
  'codex_signed_out',
  'provider_not_installed',
  'provider_settings_broken',
  'provider_signed_out',
  'provider_key_refused',
  'provider_suspended',
  'provider_folder_not_trusted',
  'provider_missing',
];

/** Which others would fail with `error` as well: all, those with the same agent, or none. */
export function reachOf(error: ApiError | null): 'all' | 'agent' | null {
  if (!error) return null;
  // Full for one agent, which has a number of its own, there is room for the others.
  if (error.code === 'chat_limit_reached' && error.params?.provider) return 'agent';
  if (OF_ALL.includes(error.code)) return 'all';
  return OF_ITS_AGENT.includes(error.code) || refusedEngine(error) ? 'agent' : null;
}
