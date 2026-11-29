import type { On, TurnUsage } from 'claude-code';
import { expect, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

const USED: TurnUsage = {
  input_tokens: 1200,
  output_tokens: 8400,
  cache_read_input_tokens: 51_000,
  cache_creation_input_tokens: 3100,
  model: 'claude-opus-5-5',
};
const ENDED = { answer: 'Done.', isAborted: false, turnId: 't1', reason: 'answer' as const };

/**
 * The session's ledger beneath the plugin: each reading answers the next of `costs` (the last
 * one again once they run out; `undefined` for a host that keeps none). Counts the readings.
 */
function ledger(on: On, costs: (number | undefined)[]) {
  let readings = 0;
  on('session.usage', () => {
    const usd = costs[Math.min(readings, costs.length - 1)];
    readings += 1;
    return {
      value: {
        startedAt: 0,
        context: { tokens: 20_000, window: 200_000, percent: 10 },
        rateLimits: [],
        ...(usd === undefined ? {} : { cost: { usd } }),
      },
    };
  });
  return { readings: () => readings };
}

function turns(on: On) {
  on('turn.start', (_, e) => ({ turnId: e.turnId }));
  on('turn.complete', (_, e) => ({ text: e.answer }));
}

test('a main turn ends with its length, its tokens and what it cost', async ($, on) => {
  const view = bridge(on);
  turns(on);
  const usage = ledger(on, [1, 1.42]);

  await view.open($);
  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  await $.turn.complete({ ...ENDED, durationMs: 72_000.4, usage: USED });
  const [ended] = await view.sent('turn_end');

  expect(ended).toEqual({
    kind: 'turn_end',
    turn: 't1',
    reason: 'answer',
    detail: '',
    durationMs: 72_000,
    usage: { input: 1200, output: 8400, cacheRead: 51_000, cacheWrite: 3100 },
    costUsd: expect.any(Number),
  });
  // The ledger's change over the turn, as JavaScript subtracts it.
  expect(ended?.costUsd).toBe(1.42 - 1);
  // One reading as the turn starts, one as it ends for both events.
  expect(usage.readings()).toBe(2);
  const told = await view.sent('turn_end', 'usage');
  expect(told.map((event) => event.kind)).toEqual(['turn_end', 'usage']);
  expect(told[1]).toMatchObject({ kind: 'usage', cost: { usd: 1.42 } });
  await view.close();
});

test('a turn the CLI counted nothing for leaves its tokens out', async ($, on) => {
  const view = bridge(on);
  turns(on);
  ledger(on, [0.5, 0.5]);

  await view.open($);
  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  await $.turn.complete({ ...ENDED, reason: 'aborted', isAborted: true, durationMs: 900 });

  expect(await view.sent('turn_end')).toEqual([
    { kind: 'turn_end', turn: 't1', reason: 'aborted', detail: '', durationMs: 900, costUsd: 0 },
  ]);
  await view.close();
});

test('a cost that fell, or that was never read, is left out', async ($, on) => {
  const view = bridge(on);
  turns(on);
  // `/clear` starts the ledger over; a host may keep none.
  ledger(on, [2, 0.1, undefined, 0.3]);

  await view.open($);
  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  await $.turn.complete({ ...ENDED, durationMs: 10, usage: USED });
  await $.turn.start({ text: 'Go on.', turnId: 't2' });
  await $.turn.complete({ ...ENDED, turnId: 't2', durationMs: 10, usage: USED });

  const ended = await view.sent('turn_end');
  expect(ended).toHaveLength(2);
  for (const event of ended) expect(event).not.toHaveProperty('costUsd');
  await view.close();
});

test('a turn ends as before when the usage cannot be read', async ($, on) => {
  // Nothing beneath answers `session.usage`, so each reading rejects.
  const view = bridge(on);
  turns(on);

  await view.open($);
  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  await $.turn.complete({ ...ENDED, durationMs: 1500, usage: USED });

  expect(await view.sent('turn_end', 'usage')).toEqual([
    {
      kind: 'turn_end',
      turn: 't1',
      reason: 'answer',
      detail: '',
      durationMs: 1500,
      usage: { input: 1200, output: 8400, cacheRead: 51_000, cacheWrite: 3100 },
    },
  ]);
  await view.close();
});

test('counts that are not whole and not negative are left out', async ($, on) => {
  const view = bridge(on);
  turns(on);
  ledger(on, [1, 1]);

  await view.open($);
  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  await $.turn.complete({ ...ENDED, durationMs: -1, usage: { ...USED, output_tokens: 1.5 } });

  expect(await view.sent('turn_end')).toEqual([
    { kind: 'turn_end', turn: 't1', reason: 'answer', detail: '', costUsd: 0 },
  ]);
  await view.close();
});

test('a subagent’s turn adds nothing to its end and reads no usage', async ($, on) => {
  const view = bridge(on);
  turns(on);
  const usage = ledger(on, [1, 2]);

  await view.open($);
  await $.turn.start({ text: 'Look around.', turnId: 'a-t1', agentId: 'a1' });
  await $.turn.complete({
    ...ENDED,
    turnId: 'a-t1',
    agentId: 'a1',
    durationMs: 3000,
    usage: USED,
  });

  expect(await view.sent('agent_end', 'turn_end')).toEqual([
    { kind: 'agent_end', agent: 'a1', reason: 'answer', answer: 'Done.' },
  ]);
  expect(usage.readings()).toBe(0);
  await view.close();
});
