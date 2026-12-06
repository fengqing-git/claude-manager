// Which host runs a conversation, as the sidebar decides it, which the daemon follows to mark the
// conversations a phone started in the phones' lists (`ChatHost::runs_conversation` in cm-proto):
// each case's `runs` in `crates/cm-proto/src/host_runs.json` is what `runsConversation` makes of
// it, and the daemon's tests check theirs against it. `CM_WRITE_HOST_RUNS=1` writes it; otherwise
// this checks it is current.
// The app's types leave Node out (`tsconfig.json`): what this needs of it comes in untyped.
// @ts-expect-error
import { readFileSync, writeFileSync } from 'node:fs';
// @ts-expect-error
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import type { ChatHost } from '@/ipc/types';
import { runsConversation } from './daemonJoin';
import { freshHost } from './daemonTestKit';
import { chatRef, INSTANCE, SESSION } from './fixtures/daemonLog';

// Vitest runs in the app's folder.
// @ts-expect-error
const CASES = resolve(process.cwd(), '../../crates/cm-proto/src/host_runs.json');
// @ts-expect-error
const isWriting = process.env.CM_WRITE_HOST_RUNS === '1';

const terminal = (kind: 'starting' | 'running' | 'exited' | 'failed'): ChatHost['terminal'] =>
  ({
    state:
      kind === 'failed'
        ? { kind, error: { code: 'internal', message: 'it broke' } }
        : kind === 'exited'
          ? { kind, status: { code: 0 } }
          : { kind },
    first: 0,
    next: 12,
    size: { cols: 100, rows: 30 },
    hasViewer: false,
  }) as ChatHost['terminal'];

const recovery = (state: 'rebuilding' | 'stopped'): ChatHost['recovery'] => ({
  state,
  cause: 'claudeEnded',
  attempt: 1,
  at: '2026-11-22T00:00:00Z',
});

/** The host the background service made for a phone's conversation, its `claude` running. */
function phoneHost(patch: Partial<ChatHost> = {}): ChatHost {
  return {
    ...freshHost('phone-host', INSTANCE),
    record: { madeFor: 'phone' },
    engine: 'daemon',
    chat: chatRef(),
    terminal: terminal('running'),
    ...patch,
  };
}

const OTHER = '99999999-2222-4333-8444-555555555555';

const hosts: { name: string; host: ChatHost; session: string }[] = [
  { name: 'running', host: phoneHost(), session: SESSION },
  { name: 'asked in capitals', host: phoneHost(), session: SESSION.toUpperCase() },
  {
    name: 'claude starting',
    host: phoneHost({ terminal: terminal('starting') }),
    session: SESSION,
  },
  { name: 'no claude yet', host: phoneHost({ terminal: null }), session: SESSION },
  { name: 'claude exited', host: phoneHost({ terminal: terminal('exited') }), session: SESSION },
  { name: 'claude failed', host: phoneHost({ terminal: terminal('failed') }), session: SESSION },
  {
    name: 'claude exited, rebuilt',
    host: phoneHost({ terminal: terminal('exited'), recovery: recovery('rebuilding') }),
    session: SESSION,
  },
  {
    name: 'claude exited, rebuilding given up',
    host: phoneHost({ terminal: terminal('exited'), recovery: recovery('stopped') }),
    session: SESSION,
  },
  {
    name: 'ended',
    host: phoneHost({ state: { kind: 'ended', endedBy: 'exited' } }),
    session: SESSION,
  },
  {
    name: 'ended with the daemon',
    host: phoneHost({ state: { kind: 'ended', endedBy: 'daemon_restarted' }, terminal: null }),
    session: SESSION,
  },
  { name: 'the app’s engine', host: phoneHost({ engine: 'app', chat: null }), session: SESSION },
  { name: 'another conversation', host: phoneHost(), session: OTHER },
];

describe('which host runs a conversation, for the phones’ lists', () => {
  it('is what the daemon’s cases say', () => {
    const cases = hosts.map(({ name, host, session }) => ({
      name,
      host,
      session,
      runs: runsConversation(host, session),
    }));
    expect(cases.filter((each) => each.runs).length).toBeGreaterThan(2);
    const written = `${JSON.stringify({ cases }, null, 2)}\n`;
    if (isWriting) {
      writeFileSync(CASES, written);
      return;
    }
    expect(readFileSync(CASES, 'utf8')).toBe(written);
  });
});
