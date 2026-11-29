/** What a slash command does here: answered by the view, or left to the terminal's own screen. */
export type SlashRoute = 'context' | 'model' | 'usage' | 'terminal' | 'pass';

const IN_VIEW: Readonly<Record<string, SlashRoute>> = {
  context: 'context',
  model: 'model',
  effort: 'model',
  cost: 'usage',
  usage: 'usage',
};

/** These open a screen in the terminal and wait there, so showing the terminal is the answer. */
const TERMINAL_SCREENS = new Set([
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
]);

export function slashRoute(text: string): SlashRoute | null {
  const name = /^\/([^\s]+)/.exec(text)?.[1];
  if (!name) return null;
  return IN_VIEW[name] ?? (TERMINAL_SCREENS.has(name) ? 'terminal' : 'pass');
}
