// The two programs a recording needs, loaded from the app's checkout: the app's mock Claude Code
// (TypeScript, run as it is through Node's type stripping) and xterm configured as the app's
// terminal. `XTERM_MODULES` names a node_modules holding @xterm/xterm and
// @xterm/addon-unicode11 6.x; it defaults to the app's own.
import { createRequire, register } from 'node:module';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
export const FIXTURES = resolve(here, '..');
const REPO = resolve(here, '../../../../..');
export const APP_SOURCE = join(REPO, 'apps/desktop/src');
const MODULES = process.env.XTERM_MODULES ?? join(REPO, 'apps/desktop/node_modules');

const require = createRequire(join(MODULES, 'loader.cjs'));
const { Terminal } = require('@xterm/xterm');
const { Unicode11Addon } = require('@xterm/addon-unicode11');

export function appTerminal(cols, rows) {
  const terminal = new Terminal({ cols, rows, scrollback: 10_000, allowProposedApi: true });
  terminal.loadAddon(new Unicode11Addon());
  terminal.unicode.activeVersion = '11';
  return terminal;
}

export const write = (terminal, data) => new Promise((done) => terminal.write(data, done));

/** The current screen, each row with trailing empty cells dropped, before `screenTail`. */
export function screenRows(terminal) {
  const { active } = terminal.buffer;
  const screen = [];
  for (let row = active.baseY; row < active.baseY + terminal.rows; row += 1) {
    screen.push(active.getLine(row)?.translateToString(true) ?? '');
  }
  return screen;
}

export async function loadMock() {
  register(pathToFileURL(join(here, 'hooks.mjs')).href);
  const cli = await import(pathToFileURL(join(APP_SOURCE, 'ipc/mock/cli.ts')).href);
  const claude = await import(pathToFileURL(join(APP_SOURCE, 'ipc/mock/scripts/claude.ts')).href);
  return { MockCliSession: cli.MockCliSession, createClaudeProgram: claude.createClaudeProgram };
}
