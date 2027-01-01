import { describe, expect, it } from 'vitest';
import type { ClaudeEngineState, ClaudeEngines, InstanceStatus } from '@/ipc/types';
import {
  cliSignInKind,
  desktopSignInOf,
  enginesOf,
  hasChoice,
  hasTwoEmails,
  isKeyDeclined,
  type KnownEngines,
  needOf,
  resolveEngine,
  showsEngine,
  terminalSignInOf,
} from './engineModel';

const OUT: ClaudeEngineState = { state: 'signed_out' };
const CLI: ClaudeEngineState = { state: 'ready', email: 'cli@example.com' };
const DESKTOP: ClaudeEngineState = { state: 'ready', email: 'app@example.com' };
const UNAUTHORIZED: ClaudeEngineState = { state: 'needs_authorization', email: 'app@example.com' };

const engines = (
  cli: ClaudeEngineState,
  desktop: ClaudeEngineState,
  auto?: 'cli' | 'desktop',
): ClaudeEngines => ({ cli, desktop, ...(auto ? { auto } : {}) });

const BOTH = engines(CLI, DESKTOP, 'cli');

describe('the engine a conversation works with', () => {
  it('is its own choice, then the account’s, then what 自動 comes to', () => {
    expect(resolveEngine(BOTH, 'desktop', 'cli')).toBe('desktop');
    expect(resolveEngine(BOTH, undefined, 'desktop')).toBe('desktop');
    expect(resolveEngine(BOTH, undefined, 'auto')).toBe('cli');
    expect(resolveEngine(engines(OUT, DESKTOP, 'desktop'), undefined, 'auto')).toBe('desktop');
    expect(resolveEngine(engines(OUT, OUT), undefined, 'auto')).toBe('cli');
  });

  it('is said where there is a choice, or it is not the obvious one', () => {
    expect(showsEngine(BOTH, 'cli')).toBe(true);
    expect(showsEngine(engines(CLI, UNAUTHORIZED, 'cli'), 'cli')).toBe(true);
    expect(showsEngine(engines(CLI, OUT, 'cli'), 'cli')).toBe(false);
    expect(showsEngine(engines(CLI, OUT, 'cli'), 'desktop')).toBe(true);
    expect(showsEngine(engines(OUT, DESKTOP, 'desktop'), 'desktop')).toBe(false);
    expect(showsEngine(engines(OUT, OUT), 'cli')).toBe(false);
    expect(showsEngine({ ...BOTH, isOneSignIn: true }, 'desktop')).toBe(false);
  });

  it('is a choice only between two sign-ins', () => {
    expect(hasChoice(BOTH)).toBe(true);
    expect(hasChoice({ ...BOTH, isOneSignIn: true })).toBe(false);
    expect(hasChoice(engines({ state: 'ended' }, DESKTOP))).toBe(true);
    expect(hasChoice(engines(OUT, DESKTOP))).toBe(false);
  });
});

describe('whose it is', () => {
  it('is said twice only for two people', () => {
    expect(hasTwoEmails(BOTH)).toBe(true);
    expect(hasTwoEmails({ ...BOTH, isOneSignIn: true })).toBe(false);
    expect(hasTwoEmails(engines(CLI, { state: 'ready', email: 'CLI@example.com' }))).toBe(false);
    expect(hasTwoEmails(engines(CLI, OUT))).toBe(false);
  });
});

describe('a Claude Desktop that named nobody', () => {
  it('is no signed-out one, until it names somebody', () => {
    const known = (desktop: ClaudeEngineState): KnownEngines => ({
      ...engines(OUT, desktop),
      desktopSignIn: 'api',
    });
    expect(desktopSignInOf(engines(OUT, OUT))).toBeUndefined();
    expect(desktopSignInOf(known(OUT))).toBe('api');
    expect(desktopSignInOf(known(UNAUTHORIZED))).toBeUndefined();
  });
});

describe('a CLI that works without an account', () => {
  const API: ClaudeEngineState = { state: 'ready', signInKind: 'api' };

  it('says with what, for as long as it works', () => {
    expect(cliSignInKind(engines(API, OUT, 'cli'))).toBe('api');
    expect(cliSignInKind(engines(CLI, OUT, 'cli'))).toBeUndefined();
    expect(cliSignInKind(engines({ ...API, state: 'ended' }, OUT))).toBeUndefined();
    expect(needOf(engines(API, OUT, 'cli'), 'cli')).toBeNull();
  });

  it('has nothing for terminals alone, nor one of a kind nobody can tell', () => {
    const terminal = (cli: ClaudeEngineState, kind: 'api' | 'token' | 'unsure') =>
      terminalSignInOf({ ...engines(cli, OUT), terminalSignIn: kind });
    expect(terminal(OUT, 'api')).toBe('api');
    expect(terminal({ state: 'ended', email: 'cli@example.com' }, 'token')).toBe('token');
    expect(terminal(OUT, 'unsure')).toBeUndefined();
    expect(terminal(API, 'token')).toBeUndefined();
    expect(terminalSignInOf(engines(OUT, OUT))).toBeUndefined();
  });
});

describe('a key the person did not agree to', () => {
  const ENDED: ClaudeEngineState = { state: 'ended', email: 'cli@example.com' };
  const withKey = (cli: ClaudeEngineState, apiKey?: ClaudeEngines['apiKey']) => ({
    ...engines(cli, OUT),
    ...(apiKey ? { apiKey } : {}),
  });

  it('is one they declined, for as long as the CLI has nothing else to work with', () => {
    expect(isKeyDeclined(withKey(OUT, 'refused'))).toBe(true);
    expect(isKeyDeclined(withKey(ENDED, 'refused'))).toBe(true);
    expect(isKeyDeclined(withKey(CLI, 'refused'))).toBe(false);
    expect(isKeyDeclined(withKey({ state: 'ready', signInKind: 'api' }, 'unasked'))).toBe(false);
    expect(isKeyDeclined(withKey(OUT, 'unknown'))).toBe(false);
    expect(isKeyDeclined(withKey(OUT))).toBe(false);
  });

  it('comes before one that only terminals read', () => {
    for (const cli of [OUT, ENDED]) {
      const terminal = { ...withKey(cli), terminalSignIn: 'api' as const };
      expect(terminalSignInOf(terminal)).toBe('api');
      expect(terminalSignInOf({ ...terminal, apiKey: 'unknown' })).toBe('api');
      expect(terminalSignInOf({ ...terminal, apiKey: 'refused' })).toBeUndefined();
    }
  });
});

describe('what an engine needs', () => {
  it('is nothing once it is ready', () => {
    expect(needOf(BOTH, 'cli')).toBeNull();
    expect(needOf(BOTH, 'desktop')).toBeNull();
  });

  it('is one authorization, saying whom it was for when Claude Desktop changed its account', () => {
    expect(needOf(engines(CLI, UNAUTHORIZED), 'desktop')).toEqual({
      kind: 'authorize',
      engine: 'desktop',
      email: 'app@example.com',
    });
    const changed = { ...UNAUTHORIZED, authorizedAs: 'old@example.com' };
    expect(needOf(engines(OUT, changed), 'desktop')).toMatchObject({
      kind: 'authorize',
      authorizedAs: 'old@example.com',
    });
  });

  it('is a new sign-in where the old one ended', () => {
    expect(needOf(engines({ ...CLI, state: 'ended' }, OUT), 'cli')).toEqual({
      kind: 'ended',
      engine: 'cli',
      email: 'cli@example.com',
    });
  });

  it('is a sign-in, either way when nobody is signed in anywhere', () => {
    expect(needOf(engines(OUT, DESKTOP), 'cli')).toEqual({ kind: 'signIn', engine: 'cli' });
    expect(needOf(engines(OUT, OUT), 'cli')).toEqual({ kind: 'nobody' });
    expect(needOf(engines(OUT, OUT), 'desktop')).toEqual({ kind: 'nobody' });
  });
});

describe('a daemon from before engines', () => {
  const status = (patch: Partial<InstanceStatus>) =>
    enginesOf({
      state: { kind: 'stopped' },
      since: '',
      sessions: 0,
      pendingRestart: false,
      signedInAs: null,
      lastError: null,
      ...patch,
    } as InstanceStatus);

  it('is read from the sign-in it names', () => {
    expect(status({})).toEqual(engines(OUT, OUT));
    expect(status({ signedInAs: 'cli@example.com' })).toEqual(engines(CLI, OUT, 'cli'));
    expect(status({ signedInAs: 'cli@example.com', signInEnded: true })).toEqual(
      engines({ ...CLI, state: 'ended' }, OUT, 'cli'),
    );
    expect(status({ signedInAs: 'app@example.com', signedInFromDesktop: true })).toEqual(
      engines(OUT, UNAUTHORIZED, 'desktop'),
    );
  });
});
