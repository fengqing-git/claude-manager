import { expect, test } from 'claude-code/testing';
import { HOOK_LIMIT_MS, POLL_MS, pollFor, TAKE_BACK_MS } from '../hooks/expiry.ts';
import { bridge, QUESTION } from './bridge.ts';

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
