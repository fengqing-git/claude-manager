import { expect, it } from 'vitest';
import { previewPlugins } from '@/ipc/mock/pluginFrames';
import type { InstalledPlugin } from '@/ipc/types';
import { availabilityOf } from './availability';

const base = previewPlugins()[0] as InstalledPlugin;
const plugin = (patch: Partial<InstalledPlugin>): InstalledPlugin => ({ ...base, ...patch });

it('tells the blocklist first, then the person’s switch, then the program', () => {
  const blocked = { action: 'disable', reason: 'unsafe' } as const;
  expect(availabilityOf(plugin({ blocked, enabled: false, state: 'running' }))).toBe('blocked');
  expect(availabilityOf(plugin({ enabled: false, state: 'running' }))).toBe('disabled');
  expect(availabilityOf(plugin({ state: 'running' }))).toBe('ready');
  expect(availabilityOf(plugin({ state: 'starting' }))).toBe('starting');
  expect(availabilityOf(plugin({ state: 'stopped' }))).toBe('stopped');
  expect(availabilityOf(plugin({ state: 'failed' }))).toBe('failed');
  expect(availabilityOf(null)).toBe('missing');
  expect(availabilityOf(undefined)).toBe('missing');
});
