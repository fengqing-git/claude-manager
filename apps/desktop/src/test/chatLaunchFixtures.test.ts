// What the app starts a chat's `claude` and bridge with, for the daemon's own launch to be held
// to (`crates/cm-daemon/src/chat/launch.rs`). The arguments are put together here as
// `bridgeSession.ts` does in `claudeArgs` and `onReady`, from the same exported helpers.
// `CM_WRITE_CHAT_FIXTURES=1` writes the file; otherwise this checks it is current.
// The app's types leave Node out (`tsconfig.json`): what this needs of it comes in untyped.
// @ts-expect-error
import { createHash } from 'node:crypto';
// @ts-expect-error
import { readFileSync, writeFileSync } from 'node:fs';
// @ts-expect-error
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { resumeArgs } from '@/features/claudeChat/bridgeSession';
import type { ChatMode } from '@/features/claudeChat/chatModel';
import { BRIDGE_SOURCE, PLUGIN_FILES } from '@/features/claudeChat/guestFiles';
import {
  effortArgs,
  launchArgs,
  launchSettings,
  modelArgs,
} from '@/features/claudeChat/launchMode';
import type { WorktreeLaunch } from '@/features/claudeChat/worktree/worktreeModel';
import { worktreeArgs, worktreeSettings } from '@/features/claudeChat/worktree/worktreeName';

// Vitest runs in the app's folder.
// @ts-expect-error
const FIXTURE = resolve(process.cwd(), '../../crates/cm-daemon/tests/chat/fixtures/launch.json');

interface Ready {
  pluginDir: string | null;
  rendezvous: string;
  claimed: boolean;
}

interface Start {
  kind: 'new' | 'resume' | 'fork';
  session: string;
}

interface Choice {
  mode?: ChatMode;
  model?: string;
  effort?: string;
  worktree?: WorktreeLaunch;
}

interface Case {
  ready: Ready;
  start: Start;
  choice: Choice;
}

const SESSION = '0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b';
const READY: Ready = {
  pluginDir: '/home/u/.cm/plugin',
  rendezvous: '/home/u/.cm/s-1.json',
  claimed: false,
};
const worktree = (name: string | null, extra: Partial<WorktreeLaunch> = {}): WorktreeLaunch => ({
  name,
  base: 'fresh',
  setsBase: false,
  isExisting: false,
  ...extra,
});

const CASES: Case[] = [
  { ready: READY, start: { kind: 'new', session: SESSION }, choice: {} },
  {
    ready: { ...READY, claimed: true },
    start: { kind: 'new', session: SESSION },
    choice: { worktree: worktree('feature-x'), effort: 'high' },
  },
  {
    ready: READY,
    start: { kind: 'resume', session: SESSION },
    choice: { mode: 'plan', model: 'opus', effort: 'xhigh' },
  },
  { ready: READY, start: { kind: 'fork', session: SESSION }, choice: { mode: 'bypass' } },
  {
    ready: READY,
    start: { kind: 'new', session: SESSION },
    choice: { worktree: worktree('feature-x', { base: 'head', setsBase: true }), mode: 'bypass' },
  },
  {
    ready: READY,
    start: { kind: 'new', session: SESSION },
    choice: { worktree: worktree('../x') },
  },
  {
    ready: READY,
    start: { kind: 'new', session: SESSION },
    choice: { worktree: worktree(null, { setsBase: true }) },
  },
  {
    ready: { ...READY, pluginDir: null },
    start: { kind: 'new', session: SESSION },
    choice: { mode: 'acceptEdits', model: 'a b', effort: 'turbo' },
  },
  {
    ready: READY,
    start: { kind: 'resume', session: SESSION },
    choice: { mode: 'auto', worktree: worktree('kept', { isExisting: true }) },
  },
  {
    ready: { ...READY, rendezvous: '/tmp/a"b\\c/é\u0001.json' },
    start: { kind: 'new', session: SESSION },
    choice: { mode: 'default', model: 'claude-opus-4-8[1m]', effort: 'max' },
  },
  {
    ready: READY,
    start: { kind: 'new', session: SESSION },
    choice: { worktree: worktree('x.lock') },
  },
  {
    ready: READY,
    start: { kind: 'new', session: SESSION },
    choice: { model: `a${'b'.repeat(100)}`, effort: 'low', worktree: worktree('a'.repeat(65)) },
  },
];

/** `claudeArgs` of `bridgeSession.ts`. */
function claudeArgs(ready: Ready, choice: Choice): string[] {
  return [
    ...(ready.pluginDir === null ? [] : ['--plugin-dir', ready.pluginDir]),
    '--settings',
    JSON.stringify({
      ...launchSettings(choice.mode),
      ...worktreeSettings(choice.worktree),
      env: { CM_RENDEZVOUS: ready.rendezvous },
    }),
    ...modelArgs(choice.model ?? null),
    ...effortArgs(choice.effort ?? null),
    ...launchArgs(choice.mode),
  ];
}

/** `onReady` of `bridgeSession.ts`, for a launch of `start`. */
function argsOf({ ready, start, choice }: Case): string[] {
  const resume = start.kind === 'new' ? undefined : start.session;
  const claim = start.kind === 'new' ? start.session : undefined;
  const plainArgs = [
    ...resumeArgs(resume, start.kind === 'fork', claim),
    ...worktreeArgs(choice.worktree),
  ];
  const taken = resume ?? (claim && ready.claimed ? claim : undefined);
  return [...claudeArgs(ready, choice), ...(taken === resume ? plainArgs : resumeArgs(taken))];
}

const TOKEN = 'ab'.repeat(32);
const BRIDGE_SESSION = 'cd'.repeat(16);

/** The `init` line of `openLink`'s `greet`. */
function initLine(claim: string | undefined): string {
  const init = {
    type: 'init',
    token: TOKEN,
    session: BRIDGE_SESSION,
    files: PLUGIN_FILES,
    ...(claim ? { claim } : {}),
  };
  return `${JSON.stringify(init)}\n`;
}

const sha256 = (text: string) => createHash('sha256').update(text, 'utf8').digest('hex');

function fixture() {
  return {
    cases: CASES.map((launch) => ({ ...launch, args: argsOf(launch) })),
    init: {
      token: TOKEN,
      session: BRIDGE_SESSION,
      claim: SESSION,
      claimedSha256: sha256(initLine(SESSION)),
      unclaimedSha256: sha256(initLine(undefined)),
    },
    programSha256: sha256(`${JSON.stringify(BRIDGE_SOURCE)}\n`),
  };
}

describe("the daemon's launch fixtures", () => {
  it('are what the app itself starts a chat with', () => {
    const made = `${JSON.stringify(fixture(), null, 2)}\n`;
    // @ts-expect-error
    if (process.env.CM_WRITE_CHAT_FIXTURES === '1') writeFileSync(FIXTURE, made);
    expect(readFileSync(FIXTURE, 'utf8')).toBe(made);
  });
});
