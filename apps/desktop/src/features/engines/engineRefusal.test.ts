import { describe, expect, it } from 'vitest';
import { apiError } from '@/ipc/errors';
import type { ClaudeEngines } from '@/ipc/types';
import { refusedEngine, refusedNeed } from './engineRefusal';

const OUT = { state: 'signed_out' } as const;
const READY = { state: 'ready', email: 'a@example.com' } as const;

const error = (
  code: 'engine_not_authorized' | 'engine_signed_out' | 'engine_sign_in_ended',
  engine: string,
) => apiError(code, 'refused', { engine, email: 'a@example.com' });

describe('a start refused for its sign-in', () => {
  it('names its engine; other errors have none', () => {
    expect(refusedEngine(error('engine_not_authorized', 'desktop'))).toBe('desktop');
    expect(refusedEngine(error('engine_signed_out', 'cli'))).toBe('cli');
    expect(refusedEngine(error('engine_sign_in_ended', 'desktop'))).toBe('desktop');
    expect(refusedEngine(apiError('proxy_timeout', 'late'))).toBeNull();
    expect(refusedEngine(null)).toBeNull();
  });

  it('says what the account needs now', () => {
    const engines: ClaudeEngines = {
      cli: OUT,
      desktop: { state: 'needs_authorization', email: 'b@example.com' },
      auto: 'desktop',
    };
    expect(refusedNeed(error('engine_not_authorized', 'desktop'), engines)).toEqual({
      kind: 'authorize',
      engine: 'desktop',
      email: 'b@example.com',
    });
  });

  it('believes the refusal over what was read before it', () => {
    const engines: ClaudeEngines = { cli: READY, desktop: READY, auto: 'cli' };
    expect(refusedNeed(error('engine_sign_in_ended', 'cli'), engines)).toEqual({
      kind: 'ended',
      engine: 'cli',
      email: 'a@example.com',
    });
    expect(refusedNeed(error('engine_not_authorized', 'desktop'), engines)).toMatchObject({
      kind: 'authorize',
    });
    expect(refusedNeed(error('engine_signed_out', 'desktop'), engines)).toEqual({
      kind: 'signIn',
      engine: 'desktop',
    });
  });
});
