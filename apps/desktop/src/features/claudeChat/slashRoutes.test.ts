import { describe, expect, it } from 'vitest';
import { panelFor, slashRoute } from './slashRoutes';

/** The screens the terminal opens, by what Claude Code does for each. */
const TERMINAL_SCREENS = [
  'add-dir',
  'agents',
  'auto-mode-setup',
  'btw',
  'bug',
  'chrome',
  'config',
  'copy',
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
  'passes',
  'permissions',
  'plugin',
  'powerup',
  'pro-trial-expired',
  'rate-limit-options',
  'release-notes',
  'remote-env',
  'resume',
  'rewind',
  'scroll-speed',
  'settings',
  'setup-bedrock',
  'setup-vertex',
  'skills',
  'status',
  'tasks',
  'theme',
  'vim',
  'workflows',
];

/** Those that open one only when nothing follows the name. */
const ALONE = ['autocompact', 'autofix-pr', 'export', 'fast', 'goal', 'sandbox', 'teleport'];

/** Those a person's own command may be called, which Claude Code runs before the screen. */
const OTHER_NAMES = [
  'allowed-tools',
  'android',
  'bashes',
  'checkpoint',
  'continue',
  'ios',
  'marketplace',
  'plugins',
  'share',
  'stats',
  'tp',
  'undo',
];
/** The one among them whose screen opens only when nothing follows the name. */
const OTHER_ALONE = 'tp';

describe('slashRoute', () => {
  it.each([
    ['/context', 'context'],
    ['/model', 'model'],
    ['/model opus', 'model'],
    ['/effort high', 'model'],
    ['/context why is it so full', 'context'],
    ['/cost', 'usage'],
    ['/cost x', 'usage'],
    ['/usage', 'usage'],
    ['/usage  ', 'usage'],
    ['/usage x', 'terminal'],
    ['/Usage\nx', 'terminal'],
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

  it.each(ALONE)('shows the terminal for /%s alone, and not with words after it', (name) => {
    expect(slashRoute(`/${name}`)).toBe('terminal');
    expect(slashRoute(`/${name}  `)).toBe('terminal');
    expect(slashRoute(`/${name} with words`)).toBe('pass');
  });

  it.each(OTHER_NAMES)(
    'takes /%s for the screen it opens, unless the person has a command by it',
    (name) => {
      const own = [{ name: 'review' }, { name }];
      expect(slashRoute(`/${name}`, [{ name: 'review' }])).toBe('terminal');
      expect(slashRoute(`/${name}`, own)).toBe('pass');
      const worded = name === OTHER_ALONE ? 'pass' : 'terminal';
      expect(slashRoute(`/${name} with words`, [{ name: 'review' }])).toBe(worded);
      expect(slashRoute(`/${name} with words`, own)).toBe('pass');
    },
  );

  it('reads a name in any case, as Claude Code does', () => {
    expect(slashRoute('/Config')).toBe('terminal');
    expect(slashRoute('/EXPORT')).toBe('terminal');
    expect(slashRoute('/Undo')).toBe('terminal');
    expect(slashRoute('/Model')).toBe('model');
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
