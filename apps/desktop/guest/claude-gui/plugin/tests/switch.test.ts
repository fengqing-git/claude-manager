import type { On } from 'claude-code';
import { type Engine, expect, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

/** What the CLI hands PreModelSwitch for a switch to Sonnet 5.5 while the cache is warm. */
const SWITCH = {
  from_model: 'claude-haiku-5-5',
  to_model: 'claude-sonnet-5-5',
  requested_model: 'sonnet',
  source: 'command' as const,
  context_tokens: 21_825,
  prompt_cache_warm: true,
  cache_ttl: '5m' as const,
  estimated_cache_write_usd: 0.08,
  pricing: 'catalog' as const,
};

/**
 * The CLI beneath: its `/model` raises PreModelSwitch and switches unless the answer was a deny or
 * an ask, which the terminal would put to the person. `beneath` stands for the settings' own hooks.
 */
function cli($: Engine, on: On, beneath: Record<string, unknown> = {}) {
  const asked: Record<string, unknown>[] = [];
  let model = 'claude-haiku-5-5';
  on('classic.PreModelSwitch', () => beneath);
  on('command.run', async (_, e) => {
    if (e.command !== 'model') return { text: '' };
    // The engine raises the classic event from its own run, as the person's `/model` would.
    const decided = (await $.classic.PreModelSwitch(SWITCH)) as Record<string, unknown>;
    asked.push(decided);
    if (decided.permissionDecision === 'allow') model = 'claude-sonnet-5-5';
    return { text: '' };
  });
  return { asked, model: () => model };
}

test('the view’s own /model goes through without the confirmation, and says the cache went', async ($, on) => {
  const session = cli($, on);
  const view = bridge(on, { model: session.model });

  await view.open($);
  await view.command({ type: 'switch_model', requestId: 'm-1', model: 'sonnet' });
  await view.clock.advance(1000);

  expect(session.asked).toEqual([{ permissionDecision: 'allow' }]);
  expect(await view.sent('model')).toEqual([
    {
      kind: 'model',
      requestId: 'm-1',
      model: 'claude-sonnet-5-5',
      text: '',
      isCacheWarm: true,
      contextTokens: 21_825,
    },
  ]);
  await view.close();
});

test('a hook beneath that asks or denies keeps its say over the view’s switch', async ($, on) => {
  const session = cli($, on, { permissionDecision: 'ask', permissionDecisionReason: 'Costly.' });
  const view = bridge(on, { model: session.model });

  await view.open($);
  await view.command({ type: 'switch_model', requestId: 'm-2', model: 'sonnet' });
  await view.clock.advance(1000);

  expect(session.asked).toEqual([
    { permissionDecision: 'ask', permissionDecisionReason: 'Costly.' },
  ]);
  expect(await view.sent('model')).toEqual([
    expect.objectContaining({ requestId: 'm-2', model: 'claude-haiku-5-5' }),
  ]);
  await view.close();
});

test('a switch the view did not ask for is left to the CLI and the person', async ($, on) => {
  const session = cli($, on);
  const view = bridge(on, { model: session.model });

  await view.open($);
  // A `/model` typed in the terminal: nothing of the view's is in flight.
  const decided = await $.classic.PreModelSwitch(SWITCH);

  expect(decided).toEqual({});
  await view.close();
});
