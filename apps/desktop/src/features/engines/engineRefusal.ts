// What a start was refused for, when it is the engine's sign-in.
import type { ApiError, ClaudeEngine, ClaudeEngines } from '@/ipc/types';
import { type EngineNeed, needOf, otherEngine } from './engineModel';

const CODES = ['engine_not_authorized', 'engine_signed_out', 'engine_sign_in_ended'] as const;

/** The engine a start was refused for; null for any other error. */
export function refusedEngine(error: ApiError | null | undefined): ClaudeEngine | null {
  if (!error || !CODES.some((code) => code === error.code)) return null;
  if (error.code === 'engine_not_authorized') return 'desktop';
  return error.params?.engine === 'desktop' ? 'desktop' : 'cli';
}

const REASONS = ['key', 'link', 'taken'] as const;
export type EngineBlock = (typeof REASONS)[number];

/** What in the account's Linux keeps the desktop engine from working at all; null for anything
 *  signing in mends. */
export function refusedBlock(error: ApiError | null | undefined): EngineBlock | null {
  if (error?.code !== 'engine_not_authorized') return null;
  return REASONS.find((reason) => reason === error.params?.reason) ?? null;
}

/**
 * What the refused start needs: as the account stands now, or as the refusal said while what is
 * known of the account is older.
 */
export function refusedNeed(error: ApiError, engines: ClaudeEngines): EngineNeed {
  const engine = refusedEngine(error) ?? 'cli';
  const need = needOf(engines, engine);
  if (need) return need;
  const email = error.params?.email;
  const whose = email ? { email } : {};
  if (error.code === 'engine_not_authorized')
    return { kind: 'authorize', engine: 'desktop', ...whose };
  if (error.code === 'engine_sign_in_ended') return { kind: 'ended', engine, ...whose };
  return needOf(engines, otherEngine(engine))?.kind === 'nobody'
    ? { kind: 'nobody' }
    : { kind: 'signIn', engine };
}
