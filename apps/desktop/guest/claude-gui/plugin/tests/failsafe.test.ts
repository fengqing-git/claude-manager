// Monitor mode against an engine whose calls throw as they are made, as a `$` missing a noun
// would, rather than reject. The tests drive this file's own copy of monitor.ts, whose state
// carries from one test to the next: the first finds the marker, and no timer looks again.
import type { EngineInterface, On } from 'claude-code';
import { expect, test } from 'claude-code/testing';
import { written } from '../hooks/journal.ts';
import {
  followCall,
  noteClassicCall,
  noteVerdict,
  recordNotification,
  recordPermission,
  recordPromptSubmit,
  recordStartUsage,
  recordTurnEnd,
  registerMonitor,
  startMonitor,
} from '../hooks/monitor.ts';
import { HOME, T0 } from './monitored.ts';

type Method = (...args: never[]) => unknown;
type Hook = ($: EngineInterface, e: object, next: (e: object) => unknown) => unknown;

const SESSION = { session_id: 'session-1', cwd: `${HOME}/shop` };

function fails(): never {
  throw new Error('no engine');
}

/** An engine whose calls throw at once, but those `working` answers. */
function engine(working: Record<string, Record<string, Method>> = {}) {
  const noun = (methods: Record<string, Method>) =>
    new Proxy(methods, { get: (_, name: string) => methods[name] ?? fails });
  return new Proxy({}, { get: (_, name: string) => noun(working[name] ?? {}) }) as EngineInterface;
}

function exited(exitCode: number, stdout = '') {
  return { exitCode, stdout, stderr: '', isStdoutTruncated: false, isStderrTruncated: false };
}

/** A monitored seat whose helper finds the marker, but whose appends throw; counted. */
function seat() {
  let appends = 0;
  const $ = engine({
    fs: { stat: async () => ({ kind: 'file', size: 8, mtimeMs: 0, isLink: false }) },
    process: {
      run: (argv: readonly string[]) => {
        if (argv[argv.length - 1] === 'check') {
          return Promise.resolve(exited(0, JSON.stringify({ home: HOME })));
        }
        appends += 1;
        throw new Error('no python3');
      },
    },
    clock: { now: async () => T0 },
    session: { id: async () => 'session-1', cwd: async () => SESSION.cwd },
  });
  return { $, appends: () => appends };
}

function monitorHooks() {
  const hooks = new Map<string, Hook>();
  registerMonitor(((name: string, hook: Hook) => {
    hooks.set(name, hook);
  }) as unknown as On);
  return hooks;
}

/** Raises the event through the plugin's hook: `next` must run once, and its answer come back. */
async function passes(hook: Hook | undefined, $: EngineInterface, e: object) {
  const answer = { from: 'beneath' };
  const sent: object[] = [];
  const result = await hook?.($, e, (given) => {
    sent.push(given);
    return answer;
  });
  expect(result).toBe(answer);
  expect(sent).toHaveLength(1);
  expect(sent[0]).toBe(e);
}

test('on a monitored seat whose calls throw, every hook passes its event on, and a write that fails holds up no later one', async () => {
  const { $, appends } = seat();
  const hooks = monitorHooks();

  // The timer cannot be set: the marker is looked for once.
  expect(() => startMonitor($)).not.toThrow();
  await recordStartUsage($);
  expect(() => recordPromptSubmit($, SESSION)).not.toThrow();
  await written();
  const first = appends();
  await passes(hooks.get('classic.SessionEnd'), $, { reason: 'other', ...SESSION });
  await written();

  expect(first).toBe(1);
  expect(appends()).toBe(2);
});

test('with an engine whose calls throw, each hook and call goes on beneath once and answers what came from it', async () => {
  const $ = engine();
  const hooks = monitorHooks();

  await passes(hooks.get('classic.SessionStart'), $, { source: 'startup', ...SESSION });
  await passes(hooks.get('classic.SessionEnd'), $, { reason: 'other', ...SESSION });

  const answer = { result: 'a.txt', text: 'a.txt', isError: false };
  let runs = 0;
  const ran = await followCall($, { tool: 'Bash', tool_use_id: 'use-1' }, async () => {
    runs += 1;
    noteVerdict($, 'use-1', 'ask');
    noteClassicCall('use-1');
    return answer;
  });
  const failure = new Error('From beneath.');
  const failed = await followCall($, { tool: 'Bash' }, () => Promise.reject(failure)).catch(
    (error: unknown) => error,
  );

  expect(ran).toBe(answer);
  expect(runs).toBe(1);
  expect(failed).toBe(failure);
  expect(() => {
    recordPermission($, { tool_name: 'Bash', ...SESSION });
    recordPromptSubmit($, SESSION);
    recordNotification($, { notification_type: 'idle_prompt', ...SESSION });
    recordTurnEnd($, 'answer', { usage: null, spent: null });
    recordTurnEnd($, 'error', { usage: null, spent: null });
  }).not.toThrow();
  await recordStartUsage($);
  await written();
});
