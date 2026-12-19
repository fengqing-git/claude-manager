import type { EngineInterface } from 'claude-code';
import { expect, test } from 'claude-code/testing';
import {
  HOOK_LIMIT_MS,
  isAtLeast,
  POLL_MS,
  pollFor,
  serveWait,
  TAKE_BACK_MS,
  UNBOUNDED_FROM,
  WAIT_TOOL,
} from '../hooks/expiry.ts';
import { ANSWERS, bridge, QUESTION } from './bridge.ts';

const START = 1_000_000;

test('a poll holds as long as it may, and no longer than the hook may wait', () => {
  expect(pollFor(undefined, START, START)).toBe(POLL_MS);
  const budget = { ms: HOOK_LIMIT_MS, remainingMs: 100_000 };
  expect(pollFor(budget, START, START)).toBe(POLL_MS);
  expect(pollFor({ ...budget, remainingMs: TAKE_BACK_MS + 5_000 }, START, START)).toBe(5_000);
  expect(pollFor({ ...budget, remainingMs: TAKE_BACK_MS }, START, START)).toBe(0);
  expect(pollFor({ ...budget, remainingMs: -1 }, START, START)).toBe(0);
});

test('a short budget keeps a quarter of itself, so one that counts the hook alone never runs out', () => {
  expect(pollFor({ ms: 8_000, remainingMs: 8_000 }, START, START)).toBe(6_000);
  expect(pollFor({ ms: 8_000, remainingMs: 2_000 }, START, START)).toBe(0);
  // Ten seconds of the hook's own time, which waiting on the bridge does not spend.
  for (const now of [START, START + 60_000, START + 600_000]) {
    expect(pollFor({ ms: 10_000, remainingMs: 9_990 }, START, now)).toBe(7_490);
  }
});

test('whatever the budget says, the card goes back before the time 2.1.330 allowed', () => {
  const lastPoll = START + HOOK_LIMIT_MS - TAKE_BACK_MS;
  expect(pollFor(undefined, START, lastPoll - 1_000)).toBe(1_000);
  expect(pollFor(undefined, START, lastPoll)).toBe(0);
  expect(pollFor({ ms: Number.POSITIVE_INFINITY, remainingMs: 1 }, START, lastPoll)).toBe(0);
  expect(pollFor({ ms: 10_000, remainingMs: 9_990 }, START, lastPoll + 1)).toBe(0);
});

test('a budget that is no number is no budget', () => {
  for (const odd of [
    { ms: Number.NaN, remainingMs: 1 },
    { ms: 0, remainingMs: 1 },
    { ms: 10_000, remainingMs: Number.NaN },
  ]) {
    expect(pollFor(odd, START, START)).toBe(POLL_MS);
  }
});

test('a question nobody answers goes to the terminal before its hook may wait no longer', async ($, on) => {
  const view = bridge(on);
  let seenBeneath: unknown = 'not asked';
  on('classic.PreToolUse', (_, e) => {
    seenBeneath = (e as Record<string, unknown>).answers;
    return {};
  });
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  const called = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
  await view.clock.advance(HOOK_LIMIT_MS - TAKE_BACK_MS + POLL_MS);
  const result = await called;

  expect(view.cancelled()).toEqual([{ id: 'p1', reason: 'expired' }]);
  expect(result.isError).not.toBe(true);
  expect(seenBeneath).toBeUndefined();
  expect(await view.sent('permission_settled')).toEqual([]);
  await view.close();
});

test('a question answered in time is never taken back', async ($, on) => {
  const view = bridge(on);
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  const called = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
  await view.clock.advance(10 * 60_000);
  await view.answer({ decision: 'allow', answers: { 'Which database?': 'Postgres' } });
  const result = await called;

  expect(result.isError).not.toBe(true);
  expect(view.cancelled()).toEqual([]);
  await view.close();
});

test('a poll with no limit holds as long as it may, however long the hook has waited', () => {
  for (const now of [START, START + HOOK_LIMIT_MS, START + 10 * HOOK_LIMIT_MS]) {
    expect(pollFor(undefined, START, now, null)).toBe(POLL_MS);
    expect(pollFor({ ms: 40_000, remainingMs: 39_990 }, START, now, null)).toBe(POLL_MS);
    expect(pollFor({ ms: 10_000, remainingMs: 9_990 }, START, now, null)).toBe(7_490);
  }
  expect(pollFor({ ms: 10_000, remainingMs: 2_000 }, START, START, null)).toBe(0);
});

test('versions are compared number by number, and anything else is no version', () => {
  expect(isAtLeast(UNBOUNDED_FROM, UNBOUNDED_FROM)).toBe(true);
  expect(isAtLeast('2.1.353', '2.1.347')).toBe(true);
  expect(isAtLeast('2.1.353 (Claude Code)', '2.1.347')).toBe(true);
  expect(isAtLeast('2.1.1000', '2.1.347')).toBe(true);
  expect(isAtLeast('2.2.0', '2.1.347')).toBe(true);
  expect(isAtLeast('3.0.0', '2.1.347')).toBe(true);
  expect(isAtLeast('2.1.346', '2.1.347')).toBe(false);
  expect(isAtLeast('2.0.999', '2.1.347')).toBe(false);
  for (const odd of [null, '', 'latest', '2.1', 'v2.1.353']) {
    expect(isAtLeast(odd, '2.1.347')).toBe(false);
  }
});

test('on a Claude Code that limits the hook, a permission nobody answers goes to the terminal in time', async ($, on) => {
  const view = bridge(on);
  on('classic.PermissionRequest', () => ({}));

  await view.open($);
  const asked = $.classic.PermissionRequest({ tool_name: 'Bash', tool_input: { command: 'ls' } });
  await view.clock.advance(HOOK_LIMIT_MS - TAKE_BACK_MS + POLL_MS);
  const result = await asked;

  expect(view.cancelled()).toEqual([{ id: 'p1', reason: 'expired' }]);
  expect(result.decision).toBeUndefined();
  expect(view.registered()).not.toContain('wait_for_view');
  await view.close();
});

test('on a newer Claude Code a permission card stays up past that time, until the person answers', async ($, on) => {
  const view = bridge(on, { cli: UNBOUNDED_FROM });
  on('classic.PermissionRequest', () => ({}));

  await view.open($);
  const asked = $.classic.PermissionRequest({ tool_name: 'Bash', tool_input: { command: 'ls' } });
  await view.clock.advance(3 * HOOK_LIMIT_MS);
  expect(view.cancelled()).toEqual([]);
  await view.answer({ decision: 'allow' });
  const result = await asked;

  expect(result.decision?.behavior).toBe('allow');
  expect(view.cancelled()).toEqual([]);
  await view.close();
});

test('on a newer Claude Code a question waits through the wait tool until the person answers', async ($, on) => {
  const view = bridge(on, { cli: '2.1.353' });
  let ranWith: unknown;
  on('tool.call', (_, e) => {
    ranWith = (e as Record<string, unknown>).answers;
    return { result: {} };
  });

  await view.open($);
  expect(view.registered()).toContain('wait_for_view');
  const called = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
  await view.clock.advance(3 * HOOK_LIMIT_MS);
  expect(view.cancelled()).toEqual([]);
  expect(view.polled()).toBeGreaterThan((3 * HOOK_LIMIT_MS) / POLL_MS - 2);
  await view.answer({ decision: 'allow', answers: ANSWERS });
  const result = await called;

  expect(result.isError).not.toBe(true);
  expect(ranWith).toEqual(ANSWERS);
  const shown = (await view.sent('tool_start', 'tool_end')).map((event) => event.tool ?? event.id);
  expect(shown.some((tool) => String(tool).includes('wait_for_view'))).toBe(false);
  await view.close();
});

test('on a newer Claude Code a plan waits through the wait tool too', async ($, on) => {
  const view = bridge(on, { cli: UNBOUNDED_FROM });
  let didRun = false;
  on('tool.call', () => {
    didRun = true;
    return { result: {} };
  });

  await view.open($);
  const called = $.tool.call({ tool: 'ExitPlanMode', plan: 'Ship it.' });
  await view.clock.advance(2 * HOOK_LIMIT_MS);
  expect(view.cancelled()).toEqual([]);
  await view.answer({ decision: 'allow' });
  await called;

  expect(didRun).toBe(true);
  await view.close();
});

test('a question whose wait tool the organization refused still goes to the terminal in time', async ($, on) => {
  const view = bridge(on, { cli: UNBOUNDED_FROM, toolsRefused: 'No tools from this plugin.' });
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  const called = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
  await view.clock.advance(HOOK_LIMIT_MS - TAKE_BACK_MS + POLL_MS);
  const result = await called;

  expect(view.cancelled()).toEqual([{ id: 'p1', reason: 'expired' }]);
  expect(result.isError).not.toBe(true);
  await view.close();
});

test('the wait tool refuses at once a call that holds no pass the plugin made for it', async ($, on) => {
  const view = bridge(on, { cli: UNBOUNDED_FROM });

  await view.open($);
  const guessed = await $.tool.call({
    tool: WAIT_TOOL,
    pass: '0123456789abcdef0123456789abcdef',
    id: 'p1',
    ms: POLL_MS,
  } as never);

  expect(guessed.deny).toBe('This tool is internal to Claude Manager.');
  expect(view.polled()).toBe(0);
  await view.close();
});

test('even a call in the plugin’s own name is refused without a pass the plugin made for it', async () => {
  const plugin = { plugin: { name: 'cm', root: '/' } } as unknown as EngineInterface;
  const input = { pass: '0123456789abcdef0123456789abcdef', id: 'p1', ms: POLL_MS };

  expect(await serveWait(plugin, input, { plugin: 'cm' })).toEqual({
    deny: 'This tool is internal to Claude Manager.',
  });
  expect(await serveWait(plugin, { id: 'p1', ms: POLL_MS }, { plugin: 'cm' })).toEqual({
    deny: 'This tool is internal to Claude Manager.',
  });
});
