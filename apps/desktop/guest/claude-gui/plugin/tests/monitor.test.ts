import type { On } from 'claude-code';
import { expect, mock, type Plugin, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';
import { HOME, lifecycle, monitored, T0 } from './monitored.ts';

const CWD = `${HOME}/shop`;
const SESSION = { session_id: 'session-1', cwd: CWD };
const PROMPT = 'Fix the login page.';
const LIMITS = [
  { kind: 'five_hour', percentUsed: 42, resetsAt: '2026-11-15T10:00:00Z' },
  { kind: 'seven_day', percentUsed: 7.5, resetsAt: '2026-11-20T00:00:00Z' },
];
const ENDED = { answer: 'Done.', durationMs: 10, isAborted: false, turnId: 't1' };
/** What the API said of a refusal: the category goes in the line, the explanation never. */
const EXPLANATION = 'The request asked for working ransomware against a hospital.';
const REFUSAL = { category: 'cyber', explanation: EXPLANATION };
/** Claude Code's own switch to a fallback model, as PostModelSwitch hands it over. */
const SWITCH = {
  from_model: 'claude-opus-5-5',
  to_model: 'claude-sonnet-5-5',
  requested_model: null,
  source: 'auto' as const,
  context_tokens: 20_000,
  prompt_cache_warm: true,
  cache_ttl: '5m' as const,
  estimated_cache_write_usd: 0.1,
  pricing: 'catalog' as const,
};

/** An organization's plugin that sends every classic event past the person's plugins. */
const ORG_CLASSIC: Plugin = {
  name: 'org',
  tier: 'prepend',
  register(on) {
    on('classic.*', (_$, e, next) => next.to(e, 'append'));
  },
};

/** One that keeps the clock and the session from the plugins beneath it: their calls fail. */
const ORG_WITHHOLDS: Plugin = {
  name: 'org',
  tier: 'prepend',
  register(on) {
    on('engine.create', async (_$, e, next) => {
      const { clock, session, ...beneath } = await next(e);
      return beneath;
    });
  },
};

/** One that sends the tool's own events past, and lets its permission request through. */
const ORG_PROMPTS: Plugin = {
  name: 'org',
  tier: 'prepend',
  register(on) {
    on('classic.PreToolUse', (_$, e, next) => next.to(e, 'append'));
  },
};

/** A seat's session in a terminal: no chat view, the clock at T0, in a folder named `shop`. */
async function terminal(on: On) {
  const clock = mock.clock(on);
  await clock.set(T0);
  on('session.id', () => ({ value: 'session-1' }));
  on('session.cwd', () => ({ value: CWD }));
  on('session.start', (_, e) => ({ cwd: e.cwd }));
  on('turn.start', (_, e) => ({ turnId: e.turnId }));
  on('turn.complete', (_, e) => ({ text: e.answer }));
  return clock;
}

/** The settings hooks beneath the plugin, for the classic events a test raises itself. */
function settingsHooks(on: On) {
  on('classic.SessionStart', () => ({}));
  on('classic.UserPromptSubmit', () => ({}));
  on('classic.SessionEnd', () => ({}));
}

/** What the lines say, less the session and the folder the test kit stamps on its own events. */
async function said(seat: ReturnType<typeof monitored>) {
  return (await seat.records()).map((record) => `${record.event} ${record.kind ?? ''}`.trim());
}

/** The session's ledger beneath the plugin: each reading answers the next of `costs`. */
function ledger(on: On, costs: number[]) {
  let readings = 0;
  on('session.usage', () => {
    const usd = costs[Math.min(readings, costs.length - 1)] ?? 0;
    readings += 1;
    return {
      value: {
        startedAt: 0,
        context: { tokens: 20_000, window: 200_000, percent: 10 },
        rateLimits: LIMITS,
        cost: { usd },
      },
    };
  });
  return { readings: () => readings };
}

const OPEN = { cwd: CWD, surface: 'terminal' as const, isInteractive: true };

test('without the marker the plugin looks for it once a minute and writes nothing', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock, 'missing');
  settingsHooks(on);
  on('classic.PostModelSwitch', () => ({}));
  const usage = ledger(on, [1]);
  on('tool.call', () => ({ result: { stdout: 'a.txt' }, text: 'a.txt' }));

  await $.session.start(OPEN);
  await $.classic.SessionStart({ source: 'startup', ...SESSION });
  await $.turn.start({ text: PROMPT, turnId: 't1' });
  await $.tool.call({ tool: 'Bash', command: 'ls' });
  await $.classic.PostModelSwitch({ ...SWITCH, ...SESSION });
  await $.turn.complete({ ...ENDED, reason: 'refusal', refusal: REFUSAL });
  await $.turn.complete({ ...ENDED, reason: 'answer' });
  await clock.advance(60_000);

  expect(await seat.lines()).toEqual([]);
  expect(seat.runs()).toEqual([]);
  expect(usage.readings()).toBe(0);
  expect(seat.looks()).toBe(2);
});

test('a marker the check refuses, or that is no file, leaves the plugin as without one', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock, 'unsafe');
  settingsHooks(on);
  const usage = ledger(on, [1]);

  await $.session.start(OPEN);
  await $.classic.SessionStart({ source: 'startup', ...SESSION });
  await $.turn.start({ text: PROMPT, turnId: 't1' });
  await $.turn.complete({ ...ENDED, reason: 'answer' });
  seat.become('folder');
  await clock.advance(60_000);
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });

  expect(await seat.lines()).toEqual([]);
  // The folder is never put to the check.
  expect(seat.runs()).toEqual(['check']);
  expect(usage.readings()).toBe(0);
});

test('each event is recorded as hook.py records it, and nothing a prompt, a call or a path holds', async ($, on) => {
  // The session is no plugin's conversation (`hooks/tools.ts`); the rest of the environment
  // stays out of reach, as before.
  on('env.get', { name: 'CM_TOOLS' }, () => ({ value: undefined }));
  const clock = await terminal(on);
  const seat = monitored(on, clock);
  settingsHooks(on);
  on('tool.call', (_, e) => {
    if (e.tool === 'Edit')
      return {
        result: 'File has not been read yet.',
        text: 'File has not been read yet.',
        isError: true,
      };
    if (e.tool === 'Write') return { deny: 'Not in this folder.' };
    return { result: { stdout: 'secret.txt' }, text: 'secret.txt' };
  });
  on('classic.PreToolUse', () => ({}));
  on('classic.PermissionRequest', () => ({}));
  on('classic.Notification', () => ({}));

  await $.session.start(OPEN);
  await $.classic.SessionStart({ source: 'startup', ...SESSION });
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });
  await $.turn.start({ text: PROMPT, turnId: 't1' });
  await $.tool.call({ tool: 'Bash', command: 'cat secret.txt' });
  await $.tool.call({
    tool: 'Edit',
    file_path: `${CWD}/login.ts`,
    old_string: 'a',
    new_string: 'b',
  });
  await $.tool.call({ tool: 'Write', file_path: '/etc/passwd', content: 'x' });
  await $.tool.call({ tool: 'mcp__github__issue', title: 'Login' });
  await $.classic.PermissionRequest({
    tool_name: 'Bash',
    tool_input: { command: 'rm -rf build' },
    ...SESSION,
  });
  await $.classic.PermissionRequest({ tool_name: 'AskUserQuestion', tool_input: {}, ...SESSION });
  await $.classic.Notification({
    notification_type: 'permission_prompt',
    message: 'Claude needs your permission',
    ...SESSION,
  });
  await $.classic.Notification({
    notification_type: 'auth_success',
    message: 'Signed in',
    ...SESSION,
  });
  await $.turn.complete({ ...ENDED, reason: 'answer' });
  await $.turn.start({ text: 'Go on.', turnId: 't2' });
  await $.turn.complete({ ...ENDED, turnId: 't2', reason: 'error' });
  await $.turn.start({ text: 'Again.', turnId: 't3' });
  await $.turn.complete({ ...ENDED, turnId: 't3', reason: 'aborted', isAborted: true });
  await $.classic.SessionEnd({ reason: 'prompt_input_exit', session_id: 'session-1', cwd: HOME });

  const lines = await seat.lines();
  expect(lines.filter((line) => !line.includes('"Usage"'))).toEqual([
    lifecycle('SessionStart'),
    lifecycle('UserPromptSubmit'),
    lifecycle('PreToolUse', 'running'),
    lifecycle('PostToolUse', 'running'),
    lifecycle('PreToolUse', 'editing'),
    lifecycle('PostToolUseFailure', 'editing'),
    // A refused call ran nothing: PreToolUse alone, as hook.py sees it.
    lifecycle('PreToolUse', 'editing'),
    lifecycle('PreToolUse', 'browsing'),
    lifecycle('PostToolUse', 'browsing'),
    lifecycle('PermissionRequest', 'permission'),
    lifecycle('PermissionRequest', 'question'),
    lifecycle('Notification', 'permission'),
    lifecycle('Stop'),
    lifecycle('StopFailure'),
    // An interrupted turn has no Stop, as Claude Code runs no Stop hook for one.
    lifecycle('SessionEnd', null, null),
  ]);
  for (const held of [
    PROMPT,
    'secret',
    'login',
    'passwd',
    'rm -rf',
    'Claude needs',
    '/home',
    'Done.',
  ]) {
    expect(lines.join('\n')).not.toContain(held);
  }
});

test('a main turn ends with its usage: the limits as read, one request and what the turn cost', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock);
  const usage = ledger(on, [0.5, 1, 1.42]);

  await $.session.start(OPEN);
  await $.turn.start({ text: PROMPT, turnId: 't1' });
  await $.turn.complete({ ...ENDED, reason: 'answer' });
  await $.turn.start({ text: 'Look around.', turnId: 'a-t1', agentId: 'a1' });
  await $.turn.complete({ ...ENDED, turnId: 'a-t1', agentId: 'a1', reason: 'answer' });

  const usages = (await seat.records()).filter((record) => record.event === 'Usage');
  expect(usages).toEqual([
    {
      v: 1,
      src: 'cm',
      event: 'Usage',
      session: 'session-1',
      at: T0,
      limits: LIMITS,
      requests: 0,
      costUsd: null,
    },
    {
      v: 1,
      src: 'cm',
      event: 'Usage',
      session: 'session-1',
      at: T0,
      limits: LIMITS,
      requests: 1,
      costUsd: 1.42 - 1,
    },
  ]);
  // One reading as the session starts, one as the main turn starts, one as it ends.
  expect(usage.readings()).toBe(3);
});

test('a turn whose usage cannot be read still counts, with no limits and no cost', async ($, on) => {
  // Nothing beneath answers `session.usage`, so each reading rejects.
  const clock = await terminal(on);
  const seat = monitored(on, clock);

  await $.session.start(OPEN);
  await $.turn.start({ text: PROMPT, turnId: 't1' });
  await $.turn.complete({ ...ENDED, reason: 'answer' });

  expect(await seat.lines()).toEqual([
    lifecycle('Stop'),
    `{"v":1,"src":"cm","event":"Usage","session":"session-1","at":${T0},"limits":[],"requests":1,"costUsd":null}`,
  ]);
});

test('a write that fails is let go, and the lines after it are written', async ($, on) => {
  // The session is no plugin's conversation (`hooks/tools.ts`); the rest of the environment
  // stays out of reach, as before.
  on('env.get', { name: 'CM_TOOLS' }, () => ({ value: undefined }));
  const clock = await terminal(on);
  const seat = monitored(on, clock);
  on('tool.call', () => ({ result: { stdout: '' }, text: '' }));

  await $.session.start(OPEN);
  seat.fail(true);
  const failed = await $.tool.call({ tool: 'Bash', command: 'ls' });
  await clock.settle();
  seat.fail(false);
  const written = await $.tool.call({ tool: 'Read', file_path: `${CWD}/a.ts` });

  expect(failed).toMatchObject({ result: { stdout: '' }, text: '' });
  expect(written).toMatchObject({ result: { stdout: '' }, text: '' });
  expect(await seat.lines()).toEqual([
    lifecycle('PreToolUse', 'reading'),
    lifecycle('PostToolUse', 'reading'),
  ]);
});

test('the marker is looked for once a minute: lines stop when it goes, and start when it is back', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock);
  settingsHooks(on);

  await $.session.start(OPEN);
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });
  await clock.settle();
  seat.become('missing');
  await clock.advance(59_000);
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });
  await clock.advance(1_000);
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });
  const runsWhileGone = seat.runs().length;
  seat.become('safe');
  await clock.advance(60_000);
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });

  // Within the minute the plugin still asks, and the helper, which checks the marker at every
  // append, writes nothing; after it the plugin asks nothing until the marker is back.
  expect(await seat.lines()).toEqual([
    lifecycle('UserPromptSubmit'),
    lifecycle('UserPromptSubmit').replace(`${T0}`, `${T0 + 120_000}`),
  ]);
  expect(seat.runs().slice(runsWhileGone)).toEqual(['check', 'append']);
});

/** How long the helper's check takes in the tests of a slow one. */
const CHECK_MS = 3_000;

test('the session starts without waiting for the look at the marker, and the lines from before it ends are written once it does', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock, 'safe', CHECK_MS);
  settingsHooks(on);

  let isStarted = false;
  const starting = $.session.start(OPEN).then(() => {
    isStarted = true;
  });
  await clock.settle();
  const startedFirst = isStarted;
  await $.classic.SessionStart({ source: 'startup', ...SESSION });
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });
  await clock.settle();
  const runsWhileLooking = seat.runs();
  await clock.advance(CHECK_MS);
  await starting;

  expect(startedFirst).toBe(true);
  expect(runsWhileLooking).toEqual(['check']);
  // Each line keeps the time of its event, not of the look.
  expect(await seat.lines()).toEqual([lifecycle('SessionStart'), lifecycle('UserPromptSubmit')]);
});

test('the lines from before a look that refuses the marker are dropped', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock, 'unsafe', CHECK_MS);
  settingsHooks(on);

  await $.session.start(OPEN);
  await $.classic.SessionStart({ source: 'startup', ...SESSION });
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });
  await clock.advance(CHECK_MS);
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });

  expect(await seat.lines()).toEqual([]);
  expect(seat.runs()).toEqual(['check']);
});

test('at most 512 lines wait for the first look, those past them are dropped, and the lines after it are written', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock, 'safe', CHECK_MS);
  settingsHooks(on);

  await $.session.start(OPEN);
  for (let index = 0; index < 520; index += 1) {
    await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });
  }
  await clock.advance(CHECK_MS);
  const held = (await seat.lines()).length;
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });

  expect(held).toBe(512);
  expect(await seat.lines()).toHaveLength(513);
});

test(
  'with the clock and the session out of reach every hook passes its event on, and the answer from beneath',
  { plugins: [ORG_WITHHOLDS] },
  async ($, on) => {
    // The session is no plugin's conversation (`hooks/tools.ts`); the rest of the environment
    // stays out of reach, as before.
    on('env.get', { name: 'CM_TOOLS' }, () => ({ value: undefined }));
    const clock = await terminal(on);
    const seat = monitored(on, clock);
    const reached: string[] = [];
    on('classic.SessionStart', () => {
      reached.push('SessionStart');
      return { additionalContext: ['From beneath.'] };
    });
    on('classic.UserPromptSubmit', () => {
      reached.push('UserPromptSubmit');
      return { block: 'Not now.' };
    });
    on('classic.Notification', () => {
      reached.push('Notification');
      return {};
    });
    on('classic.PermissionRequest', () => ({ decision: { behavior: 'allow' as const } }));
    on('classic.SessionEnd', () => {
      reached.push('SessionEnd');
      return {};
    });
    on('tool.check', () => ({ decision: 'ask' }));
    on('tool.call', () => ({ result: { stdout: 'a.txt' }, text: 'ran' }));

    await $.session.start(OPEN);
    const started = await $.classic.SessionStart({ source: 'startup', ...SESSION });
    const submitted = await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });
    const verdict = await $.tool.check({ tool: 'Bash', input: { command: 'ls' } });
    const ran = await $.tool.call({ tool: 'Bash', command: 'ls' });
    const permission = await $.classic.PermissionRequest({
      tool_name: 'Bash',
      tool_input: {},
      ...SESSION,
    });
    await $.classic.Notification({
      notification_type: 'idle_prompt',
      message: 'Claude is waiting',
      ...SESSION,
    });
    await $.turn.start({ text: PROMPT, turnId: 't1' });
    const ended = await $.turn.complete({ ...ENDED, reason: 'answer' });
    await $.classic.SessionEnd({ reason: 'other', ...SESSION });

    expect(reached).toEqual(['SessionStart', 'UserPromptSubmit', 'Notification', 'SessionEnd']);
    expect(started).toMatchObject({ additionalContext: ['From beneath.'] });
    expect(submitted).toMatchObject({ block: 'Not now.' });
    expect(verdict.decision).toBe('ask');
    expect(ran).toMatchObject({ result: { stdout: 'a.txt' }, text: 'ran' });
    expect(permission.decision).toEqual({ behavior: 'allow' });
    expect(ended.text).toBe('Done.');
    // No line can be stamped without the clock.
    expect(await seat.lines()).toEqual([]);
  },
);

test('every hook passes its event on, and the answer from beneath, as without the marker', async ($, on) => {
  // The session is no plugin's conversation (`hooks/tools.ts`); the rest of the environment
  // stays out of reach, as before.
  on('env.get', { name: 'CM_TOOLS' }, () => ({ value: undefined }));
  const clock = await terminal(on);
  monitored(on, clock);
  const reached: string[] = [];
  on('classic.SessionStart', () => {
    reached.push('SessionStart');
    return { additionalContext: ['From beneath.'] };
  });
  on('classic.UserPromptSubmit', (_, e) => {
    reached.push(`UserPromptSubmit ${e.prompt}`);
    return { block: 'Not now.' };
  });
  on('classic.PermissionRequest', (_, e) => ({
    decision:
      e.tool_name === 'Grep'
        ? { behavior: 'deny' as const, message: 'No.' }
        : { behavior: 'allow' as const },
  }));
  on('classic.SessionEnd', (_, e) => {
    reached.push(`SessionEnd ${e.reason}`);
    return {};
  });
  on('tool.check', () => ({ decision: 'ask' }));
  on('tool.call', (_, e) => ({ result: { stdout: String(e.tool) }, text: 'ran' }));

  await $.session.start(OPEN);
  const started = await $.classic.SessionStart({ source: 'clear', ...SESSION });
  const submitted = await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });
  const verdict = await $.tool.check({ tool: 'Bash', input: { command: 'ls' } });
  const permission = await $.classic.PermissionRequest({
    tool_name: 'Grep',
    tool_input: {},
    ...SESSION,
  });
  const ran = await $.tool.call({ tool: 'Bash', command: 'ls' });
  await $.turn.start({ text: PROMPT, turnId: 't1' });
  const ended = await $.turn.complete({ ...ENDED, reason: 'answer' });
  await $.classic.SessionEnd({ reason: 'clear', ...SESSION });

  expect(reached).toEqual(['SessionStart', `UserPromptSubmit ${PROMPT}`, 'SessionEnd clear']);
  expect(started).toMatchObject({ additionalContext: ['From beneath.'] });
  expect(submitted).toMatchObject({ block: 'Not now.' });
  expect(verdict.decision).toBe('ask');
  expect(permission.decision).toEqual({ behavior: 'deny', message: 'No.' });
  expect(ran).toMatchObject({ result: { stdout: 'Bash' }, text: 'ran' });
  expect(ended.text).toBe('Done.');
});

test('a session with a chat view is mirrored and recorded from one reading of its usage', async ($, on) => {
  const view = bridge(on, { cwd: CWD });
  await view.clock.set(T0);
  const seat = monitored(on, view.clock);
  const usage = ledger(on, [0.5, 1, 1.42]);
  on('turn.start', (_, e) => ({ turnId: e.turnId }));
  on('turn.complete', (_, e) => ({ text: e.answer }));
  on('tool.call', () => ({ result: { stdout: '' }, text: '' }));

  await view.open($);
  await $.turn.start({ text: PROMPT, turnId: 't1' });
  await $.tool.call({ tool: 'Bash', command: 'ls' });
  await $.turn.complete({ ...ENDED, reason: 'answer' });

  const [ended] = await view.sent('turn_end');
  expect(ended?.costUsd).toBe(1.42 - 1);
  expect(await view.sent('tool_start', 'tool_end')).toHaveLength(2);
  const records = await seat.records();
  expect(records.map((record) => record.event)).toEqual([
    'Usage',
    'PreToolUse',
    'PostToolUse',
    'Stop',
    'Usage',
  ]);
  expect(records[4]?.costUsd).toBe(1.42 - 1);
  expect(usage.readings()).toBe(3);
  await view.close();
});

test(
  'a call whose classic events are sent past the plugin is told from its own events',
  { plugins: [ORG_CLASSIC] },
  async ($, on) => {
    // The session is no plugin's conversation (`hooks/tools.ts`); the rest of the environment
    // stays out of reach, as before.
    on('env.get', { name: 'CM_TOOLS' }, () => ({ value: undefined }));
    const clock = await terminal(on);
    const seat = monitored(on, clock);
    on('tool.check', () => ({ decision: 'ask' }));
    on('classic.PreToolUse', () => ({}));
    on('classic.PermissionRequest', () => ({ decision: { behavior: 'allow' as const } }));
    on('classic.Stop', () => ({}));
    on('tool.call', () => ({ result: {}, text: '' }));

    await $.session.start(OPEN);
    await $.turn.start({ text: PROMPT, turnId: 't1' });
    await $.tool.call({ tool: 'Bash', command: 'ls' });
    await $.classic.Stop({ stop_hook_active: false, ...SESSION });
    await $.turn.complete({ ...ENDED, reason: 'answer' });

    expect((await seat.lines()).filter((line) => !line.includes('"Usage"'))).toEqual([
      lifecycle('PreToolUse', 'running'),
      lifecycle('PermissionRequest', 'permission'),
      lifecycle('PostToolUse', 'running'),
      lifecycle('Stop'),
    ]);
  },
);

test(
  'a permission request told from the ask is not told again when its classic event comes',
  { plugins: [ORG_PROMPTS] },
  async ($, on) => {
    // The session is no plugin's conversation (`hooks/tools.ts`); the rest of the environment
    // stays out of reach, as before.
    on('env.get', { name: 'CM_TOOLS' }, () => ({ value: undefined }));
    const clock = await terminal(on);
    const seat = monitored(on, clock);
    on('tool.check', () => ({ decision: 'ask' }));
    on('classic.PreToolUse', () => ({}));
    on('tool.call', () => ({ result: {}, text: '' }));
    on('classic.PermissionRequest', () => ({ decision: { behavior: 'allow' as const } }));

    await $.session.start(OPEN);
    await $.tool.call({ tool: 'Bash', command: 'ls' });

    expect(await seat.lines()).toEqual([
      lifecycle('PreToolUse', 'running'),
      lifecycle('PermissionRequest', 'permission'),
      lifecycle('PostToolUse', 'running'),
    ]);
  },
);

test('a call whose PreToolUse reached the plugin waits for its own PermissionRequest', async ($, on) => {
  // The session is no plugin's conversation (`hooks/tools.ts`); the rest of the environment
  // stays out of reach, as before.
  on('env.get', { name: 'CM_TOOLS' }, () => ({ value: undefined }));
  const clock = await terminal(on);
  const seat = monitored(on, clock);
  on('tool.check', () => ({ decision: 'ask' }));
  on('classic.PreToolUse', () => ({}));
  on('classic.PermissionRequest', () => ({ decision: { behavior: 'allow' as const } }));
  on('tool.call', () => ({ result: {}, text: '' }));

  await $.session.start(OPEN);
  await $.tool.call({ tool: 'Bash', command: 'ls' });

  expect(await said(seat)).toEqual([
    'PreToolUse running',
    'PermissionRequest permission',
    'PostToolUse running',
  ]);
  // The classic event's own line: the test kit names a session of its own in the events it
  // raises, where a line told from the ask names the one `$.session.id()` answers.
  expect((await seat.records())[1]?.session).not.toBe('session-1');
});

/** The line where the environment can be read, so that it says whose session it is about. */
function about(desktop: string | null, line: string) {
  return JSON.stringify({ ...JSON.parse(line), v: 2, desktop });
}

/**
 * The process environment two copies of the plugin share, as `$.env` reads and sets it; `racer`
 * is another copy whose name lands just after each one this copy sets.
 */
function environment(on: On, racer?: string) {
  const variables = new Map<string, string>();
  on('env.get', (_, e) => ({ value: variables.get(e.name) }));
  on('env.set', (_, e) => {
    if (e.value === undefined) variables.delete(e.name);
    else variables.set(e.name, racer ?? e.value);
    return { value: {} };
  });
  return variables;
}

test('a session another copy of the plugin in this process writes for is left to it', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock);
  const variables = environment(on);
  const other = 'session-1 00000000-0000-4000-8000-000000000000';
  variables.set('CM_MONITOR_WRITER', other);
  settingsHooks(on);
  ledger(on, [1, 1.42]);

  await $.session.start(OPEN);
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });
  await $.turn.start({ text: PROMPT, turnId: 't1' });
  await $.turn.complete({ ...ENDED, reason: 'answer' });

  expect(await seat.lines()).toEqual([]);
  expect(seat.runs()).toEqual(['check']);
  expect(variables.get('CM_MONITOR_WRITER')).toBe(other);
});

test('of two copies that name themselves at once, the one whose name stands writes', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock);
  environment(on, 'session-1 00000000-0000-4000-8000-000000000000');
  settingsHooks(on);

  await $.session.start(OPEN);
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });

  expect(await seat.lines()).toEqual([]);
});

test('the first copy to name itself writes every line of the session', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock);
  const variables = environment(on);
  settingsHooks(on);

  await $.session.start(OPEN);
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });
  await clock.settle();
  const named = variables.get('CM_MONITOR_WRITER');
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });

  expect(named).toMatch(/^session-1 [0-9a-f-]{36}$/);
  expect(variables.get('CM_MONITOR_WRITER')).toBe(named);
  expect(await seat.lines()).toEqual([
    about(null, lifecycle('UserPromptSubmit')),
    about(null, lifecycle('UserPromptSubmit')),
  ]);
});

test('a session of Claude Desktop’s is recorded with the account it names', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock);
  const variables = environment(on);
  variables.set('CLAUDE_CODE_ENTRYPOINT', 'claude-desktop');
  variables.set('CLAUDE_CODE_USER_EMAIL', 'seat@example.com');
  settingsHooks(on);
  ledger(on, [1, 1.42]);

  await $.session.start(OPEN);
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });
  await $.turn.start({ text: PROMPT, turnId: 't1' });
  await $.turn.complete({ ...ENDED, reason: 'answer' });

  const records = await seat.records();
  expect(records.map((record) => record.event)).toContain('Usage');
  for (const record of records) {
    expect(record).toMatchObject({ v: 2, desktop: 'seat@example.com' });
  }
});

test('a writer named for another session, as a process started from one inherits it, is no claim', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock);
  const variables = environment(on);
  variables.set('CM_MONITOR_WRITER', 'parent-session 00000000-0000-4000-8000-000000000000');
  settingsHooks(on);

  await $.session.start(OPEN);
  await $.classic.UserPromptSubmit({ prompt: PROMPT, ...SESSION });

  expect(await seat.lines()).toEqual([about(null, lifecycle('UserPromptSubmit'))]);
  expect(variables.get('CM_MONITOR_WRITER')).toMatch(/^session-1 /);
});

/** The line `cm` writes for a turn the API's safeguards ended, in the session the tests run. */
function refused(category: string | null, project: string | null = 'shop') {
  const named = (value: string | null) => (value === null ? 'null' : `"${value}"`);
  return `{"v":1,"src":"cm","event":"Refusal","session":"session-1","project":${named(project)},"category":${named(category)},"at":${T0}}`;
}

const SWITCHED = `{"v":1,"src":"cm","event":"AutoModelSwitch","session":"session-1","project":"shop","at":${T0}}`;

test('a turn the safeguards ended is recorded with its category alone, the main loop’s and a subagent’s', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock);

  await $.session.start(OPEN);
  await $.turn.start({ text: PROMPT, turnId: 't1' });
  const ended = await $.turn.complete({ ...ENDED, reason: 'refusal', refusal: REFUSAL });
  await $.turn.start({ text: 'Look around.', turnId: 'a-t1', agentId: 'a1' });
  await $.turn.complete({
    ...ENDED,
    turnId: 'a-t1',
    agentId: 'a1',
    reason: 'refusal',
    refusal: { category: null, explanation: EXPLANATION },
  });
  await $.turn.start({ text: 'Go on.', turnId: 't2' });
  await $.turn.complete({ ...ENDED, turnId: 't2', reason: 'answer' });

  expect(ended.text).toBe('Done.');
  const lines = await seat.lines();
  expect(lines.filter((line) => !line.includes('"Usage"'))).toEqual([
    refused('cyber'),
    // The refused turn still ends as any turn does; a subagent's end is no Stop.
    lifecycle('Stop'),
    refused(null),
    lifecycle('Stop'),
  ]);
  for (const held of [EXPLANATION, 'ransomware', PROMPT, 'Look around', 'Done.', '/home']) {
    expect(lines.join('\n')).not.toContain(held);
  }
});

test('a refusal in a session of Claude Desktop’s is recorded with the account it names', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock);
  const variables = environment(on);
  variables.set('CLAUDE_CODE_ENTRYPOINT', 'claude-desktop');
  variables.set('CLAUDE_CODE_USER_EMAIL', 'seat@example.com');
  on('classic.PostModelSwitch', () => ({}));

  await $.session.start(OPEN);
  await $.classic.PostModelSwitch({ ...SWITCH, ...SESSION });
  await $.turn.complete({ ...ENDED, agentId: 'a1', reason: 'refusal', refusal: REFUSAL });

  expect(await seat.lines()).toEqual([
    about('seat@example.com', SWITCHED),
    about('seat@example.com', refused('cyber')),
  ]);
});

test('a category not in the server’s shape is no category, and the refusal is still recorded', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock);
  const odd: unknown[] = [
    'Cyber',
    ' cyber',
    'cyber\n',
    '_x',
    'c'.repeat(65),
    42,
    { name: 'cyber' },
  ];

  await $.session.start(OPEN);
  for (const category of odd) {
    await $.turn.complete({
      ...ENDED,
      agentId: 'a1',
      reason: 'refusal',
      refusal: { category: category as string, explanation: null },
    });
  }
  await $.turn.complete({
    ...ENDED,
    agentId: 'a1',
    reason: 'refusal',
    refusal: { category: 'bio_2.x-y', explanation: null },
  });

  expect(await seat.lines()).toEqual([...odd.map(() => refused(null)), refused('bio_2.x-y')]);
});

test('only Claude Code’s own switch of the model is recorded, and every switch goes on as it came', async ($, on) => {
  const clock = await terminal(on);
  const seat = monitored(on, clock);
  const reached: string[] = [];
  on('classic.PostModelSwitch', (_, e) => {
    reached.push(e.source);
    return { additionalContext: [`Now on ${e.to_model}.`] };
  });

  await $.session.start(OPEN);
  const answers = [];
  for (const source of ['command', 'picker', 'sdk', 'resume', 'auto'] as const) {
    answers.push(await $.classic.PostModelSwitch({ ...SWITCH, source, ...SESSION }));
  }

  expect(reached).toEqual(['command', 'picker', 'sdk', 'resume', 'auto']);
  for (const answer of answers) {
    expect(answer).toMatchObject({ additionalContext: ['Now on claude-sonnet-5-5.'] });
  }
  expect(await seat.lines()).toEqual([SWITCHED]);
});

test(
  'with the clock out of reach a refusal and a switch pass on as they came, and nothing is written',
  { plugins: [ORG_WITHHOLDS] },
  async ($, on) => {
    const clock = await terminal(on);
    const seat = monitored(on, clock);
    on('classic.PostModelSwitch', () => ({ additionalContext: ['From beneath.'] }));

    await $.session.start(OPEN);
    const switched = await $.classic.PostModelSwitch({ ...SWITCH, ...SESSION });
    await $.turn.start({ text: PROMPT, turnId: 't1' });
    const ended = await $.turn.complete({ ...ENDED, reason: 'refusal', refusal: REFUSAL });

    expect(switched).toMatchObject({ additionalContext: ['From beneath.'] });
    expect(ended.text).toBe('Done.');
    expect(await seat.lines()).toEqual([]);
  },
);
