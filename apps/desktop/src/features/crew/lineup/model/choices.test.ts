import { describe, expect, it } from 'vitest';
import type { AgentOptions, HostAgent } from '@/ipc/types';
import { choicesOf, effortsFor, keepsTier, tiersFor } from './choices';

const codex: HostAgent = {
  id: 'a1',
  name: 'Codex',
  kind: 'codex',
  program: '/opt/codex',
  args: [],
  model: 'gpt-5.5',
  concurrency: 1,
};
const options: AgentOptions = {
  models: [
    { id: 'gpt-5.5', label: 'GPT-5.5', efforts: ['low', 'high'], isDefault: false },
    { id: 'mini', label: 'Mini', efforts: [], isDefault: true },
  ],
};

describe('what a card may choose', () => {
  it('gives an account Claude Code’s models and efforts', () => {
    const choices = choicesOf({ account: 'x' }, undefined, { isPending: false });
    expect(choices.models.map((model) => model.value)).toContain('opus');
    expect(effortsFor(choices, undefined)).toContain('xhigh');
    expect(tiersFor(choices, 'opus')).toEqual([]);
  });

  it('gives an agent what it said, its own set model being the one in use', () => {
    const choices = choicesOf({ agent: 'a1' }, codex, { data: options, isPending: false });
    expect(choices.fallback?.value).toBe('gpt-5.5');
    expect(effortsFor(choices, undefined)).toEqual(['low', 'high']);
    expect(effortsFor(choices, 'mini')).toEqual([]);
  });

  it('offers nothing while it cannot be asked', () => {
    expect(choicesOf({ agent: 'a1' }, codex, { isPending: true }).state).toBe('loading');
    expect(
      choicesOf({ agent: 'a1' }, codex, {
        data: { models: [], problem: 'gone' },
        isPending: false,
      }).state,
    ).toBe('unreadable');
    expect(choicesOf({ agent: 'a1' }, undefined, { isPending: false }).models).toEqual([]);
  });

  it('gives the speeds of the model in use, for Codex alone', () => {
    const fast = { id: 'priority', label: 'Fast' };
    const [first, second] = options.models;
    const data = {
      models: [{ ...first, tiers: [fast] }, second],
    } as AgentOptions;
    const choices = choicesOf({ agent: 'a1' }, codex, { data, isPending: false });
    expect(tiersFor(choices, undefined)).toEqual([fast]);
    expect(tiersFor(choices, 'mini')).toEqual([]);
    expect(tiersFor(choices, 'not-listed')).toEqual([]);
    const other = { ...codex, kind: 'antigravity' } as HostAgent;
    const none = choicesOf({ agent: 'a1' }, other, { data, isPending: false });
    expect(tiersFor(none, undefined)).toEqual([]);
  });

  it('keeps a speed only while the model lists it, the standard one wherever any is', () => {
    const tiers = [{ id: 'priority', label: 'Fast' }];
    const [first, second] = options.models;
    const data = { models: [{ ...first, tiers }, second] } as AgentOptions;
    const choices = choicesOf({ agent: 'a1' }, codex, { data, isPending: false });
    expect(keepsTier(choices, 'gpt-5.5', 'priority')).toBe(true);
    expect(keepsTier(choices, 'gpt-5.5', 'default')).toBe(true);
    expect(keepsTier(choices, 'gpt-5.5', 'ultrafast')).toBe(false);
    expect(keepsTier(choices, 'mini', 'default')).toBe(false);
    expect(keepsTier(choices, 'mini', undefined)).toBe(true);
  });
});
