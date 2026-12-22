import { describe, expect, it } from 'vitest';
import { modelRows } from '@/features/claudeChat/modelCatalog';
import type { AgentOptions, HostAgent } from '@/ipc/types';
import { choicesOf, effortsFor, keepsTier, modelName, patchForModel, tiersFor } from './choices';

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
  it('gives an account what its Claude Code offers, a model nobody here knows too', () => {
    const levels = ['low', 'high', 'ultra'];
    const rows = modelRows([
      { id: 'opus', label: 'Opus 6', model: 'claude-opus-6', efforts: levels },
      { id: 'haiku', label: 'Haiku 6', model: 'claude-haiku-6', efforts: [] },
      { id: 'claude-opus-5-6', label: 'Opus 5.6', efforts: ['low', 'high'], isOlder: true },
    ]);
    const choices = choicesOf(
      { account: 'x' },
      undefined,
      { isPending: false },
      {
        rows,
        defaultModel: 'claude-opus-6',
        isPending: false,
      },
    );
    expect(choices.models.map((model) => model.name)).toEqual(['Opus 6', 'Haiku 6', 'Opus 5.6']);
    expect(choices).toMatchObject({ takesAnyModel: true, state: 'ready' });
    // With none set: those of the one it picks by itself.
    expect(effortsFor(choices, undefined)).toEqual(levels);
    expect(effortsFor(choices, 'haiku')).toEqual([]);
    expect(effortsFor(choices, 'claude-opus-5-6')).toEqual(['low', 'high']);
    // One in no list may take any of them.
    expect(effortsFor(choices, 'claude-saga-7-1')).toEqual(levels);
    expect(modelName(choices, 'claude-saga-7-1')).toBe('Saga 7.1');
    expect(tiersFor(choices, 'opus')).toEqual([]);
  });

  it('gives an account the usual efforts while its list is not known', () => {
    const unread = choicesOf({ account: 'x' }, undefined, { isPending: false });
    expect(unread).toMatchObject({ models: [], fallback: null, state: 'ready' });
    expect(effortsFor(unread, undefined)).toEqual(['low', 'medium', 'high', 'xhigh', 'max']);
    const reading = { rows: [], isPending: true };
    expect(choicesOf({ account: 'x' }, undefined, { isPending: false }, reading).state).toBe(
      'loading',
    );
  });

  it('lets an effort go with a model that does not take it', () => {
    const rows = modelRows([
      { id: 'opus', label: 'Opus 6', efforts: ['low', 'ultra'] },
      { id: 'sonnet', label: 'Sonnet 6', efforts: ['low'] },
    ]);
    const account = { rows, isPending: false };
    const choices = choicesOf({ account: 'x' }, undefined, { isPending: false }, account);
    expect(patchForModel(choices, { effort: 'ultra' }, 'sonnet')).toEqual({
      model: 'sonnet',
      effort: undefined,
    });
    expect(patchForModel(choices, { effort: 'ultra' }, 'opus')).toEqual({ model: 'opus' });
    expect(patchForModel(choices, { effort: 'low' }, 'sonnet')).toEqual({ model: 'sonnet' });
  });

  it('gives an agent what it said, its own set model being the one in use', () => {
    const choices = choicesOf({ agent: 'a1' }, codex, { data: options, isPending: false });
    expect(choices.fallback?.value).toBe('gpt-5.5');
    expect(choices.takesAnyModel).toBe(false);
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
