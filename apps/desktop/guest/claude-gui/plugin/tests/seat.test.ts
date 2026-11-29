import { expect, test, tier } from 'claude-code/testing';
import { bridge } from './bridge.ts';

// Where an organization's managed settings seat the plugin ahead of its security plugin.
tier('prepend');

test('hello names the tier an organization seats the plugin in', async ($, on) => {
  const view = bridge(on);

  await view.open($);

  expect(view.hello()?.tier).toBe('prepend');
  await view.close();
});
