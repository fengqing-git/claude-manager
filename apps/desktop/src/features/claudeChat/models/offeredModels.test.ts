import { expect, it, vi } from 'vitest';
import { askModels } from './offeredModels';

it.each([
  ['claude', 'claude.models', { instance: 'a' }],
  ['codex', 'codex.models', { instance: 'a' }],
  ['antigravity', 'provider.models', { instance: 'a', provider: 'antigravity' }],
] as const)('asks the daemon for the models of %s in its own way', async (provider, ...asked) => {
  const call = vi.fn().mockResolvedValue({ models: [] });
  await askModels({ call }, { provider, instance: 'a' });
  expect(call.mock.calls).toEqual([asked]);
});
