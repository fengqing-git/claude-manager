import { expect, it } from 'vitest';
import { computeVariables, pluginAppearance, VARIABLES } from './appearance';

/** Published to plugin authors: names are only ever added, never changed. */
const PUBLISHED = [
  '--cm-background',
  '--cm-card',
  '--cm-field',
  '--cm-control',
  '--cm-separator',
  '--cm-border',
  '--cm-text',
  '--cm-text-secondary',
  '--cm-text-disabled',
  '--cm-accent',
  '--cm-on-accent',
  '--cm-link',
  '--cm-success',
  '--cm-warning',
  '--cm-danger',
  '--cm-focus',
  '--cm-radius-small',
  '--cm-radius-medium',
  '--cm-radius-large',
  '--cm-space',
  '--cm-font',
  '--cm-font-mono',
  '--cm-font-size-small',
  '--cm-font-size-body',
  '--cm-font-size-large',
  '--cm-font-size-title',
];

it('publishes every variable plugin pages may use, each once, from a token of the app', () => {
  const names = VARIABLES.map(([name]) => name);
  for (const name of PUBLISHED) expect(names, name).toContain(name);
  expect(new Set(names).size).toBe(names.length);
  for (const [, token] of VARIABLES) expect(token).toMatch(/^--[a-z][a-z0-9-]*$/);
});

it('computes a value for each variable and leaves nothing behind', () => {
  const before = document.body.childElementCount;
  const values = computeVariables();
  expect(Object.keys(values).sort()).toEqual(VARIABLES.map(([name]) => name).sort());
  expect(document.body.childElementCount).toBe(before);
});

it('tells the page the theme, language and motion', () => {
  document.documentElement.dataset.theme = 'dark';
  const appearance = pluginAppearance();
  expect(appearance.theme).toBe('dark');
  expect(['zh-TW', 'zh-CN', 'en', 'ja']).toContain(appearance.locale);
  expect(typeof appearance.reducedMotion).toBe('boolean');
  delete document.documentElement.dataset.theme;
});
