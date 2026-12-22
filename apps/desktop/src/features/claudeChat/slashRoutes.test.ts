import { describe, expect, it } from 'vitest';
import { panelFor, slashRoute } from './slashRoutes';

/** The screens the terminal opens, as this app listed them before the daemon shared the table. */
const TERMINAL_SCREENS = [
  'add-dir',
  'agents',
  'bug',
  'chrome',
  'config',
  'doctor',
  'feedback',
  'help',
  'hooks',
  'ide',
  'install-github-app',
  'install-slack-app',
  'keybindings',
  'login',
  'logout',
  'mcp',
  'memory',
  'mobile',
  'output-style',
  'permissions',
  'plugin',
  'release-notes',
  'remote-env',
  'resume',
  'rewind',
  'settings',
  'skills',
  'status',
  'tasks',
  'theme',
  'vim',
];

describe('slashRoute', () => {
  it.each([
    ['/context', 'context'],
    ['/model', 'model'],
    ['/effort high', 'model'],
    ['/cost', 'usage'],
    ['/usage', 'usage'],
    ['/config', 'terminal'],
    ['/compact keep the plan', 'pass'],
    ['/some-skill', 'pass'],
  ])('sends %s to %s', (text, route) => {
    expect(slashRoute(text)).toBe(route);
  });

  it.each(TERMINAL_SCREENS)('shows the terminal for /%s', (name) => {
    expect(slashRoute(`/${name}`)).toBe('terminal');
    expect(slashRoute(`/${name} with words`)).toBe('terminal');
  });

  it('sends a name the table does not hold, even one an object has of its own', () => {
    expect(slashRoute('/constructor')).toBe('pass');
    expect(slashRoute('/toString')).toBe('pass');
  });

  it('leaves ordinary text alone', () => {
    expect(slashRoute('fix the /tmp path')).toBeNull();
    expect(slashRoute('')).toBeNull();
  });
});

describe('panelFor', () => {
  it('answers a command typed alone, and leaves one with words or attachments to Claude Code', () => {
    expect(panelFor('/model', false)).toBe('model');
    expect(panelFor('/context', false)).toBe('usage');
    expect(panelFor('/cost', false)).toBe('usage');
    expect(panelFor('/model opus', false)).toBeNull();
    expect(panelFor('/usage', true)).toBeNull();
    expect(panelFor('/compact', false)).toBeNull();
    expect(panelFor('usage', false)).toBeNull();
  });
});
