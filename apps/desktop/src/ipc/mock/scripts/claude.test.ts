import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { screenTail } from '@/features/terminal/screenTail';
import { createMockConnection, type MockConnection } from '../index';
import { startClaude } from './claudeTestKit';
import { renderScreen } from './terminalScreen';

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

type Claude = ReturnType<typeof startClaude>;

const SHIFT_TAB = '\x1b[Z';
const paste = (text: string) => `\x1b[200~${text}\x1b[201~`;
const shown = (claude: Claude) => renderScreen(claude.screen()).join('\n');
const FOOTERS: [string, string][] = [
  ['? for shortcuts', 'default'],
  ['accept edits on', 'acceptEdits'],
  ['plan mode on', 'plan'],
  ['auto mode on', 'auto'],
  ['bypass permissions on', 'bypass'],
];
/** The mode its footer says, in the last row the terminal shows; null without a footer. */
function modeOf(claude: Claude): string | null {
  const last = screenTail(renderScreen(claude.screen()), 1);
  return FOOTERS.find(([words]) => last.includes(words))?.[1] ?? null;
}
/** The rows of the input box, the last box drawn, without its frame. */
function boxOf(claude: Claude): string[] {
  const rows = renderScreen(claude.screen());
  const top = rows.findLastIndex((row) => row.startsWith('╭'));
  const bottom = rows.findIndex((row, index) => index > top && row.startsWith('╰'));
  return rows.slice(top + 1, bottom).map((row) => row.slice(2, -1).trimEnd());
}

async function started(args: readonly string[] = []): Promise<Claude> {
  const claude = startClaude(connection, args);
  await vi.advanceTimersByTimeAsync(1000);
  return claude;
}

describe('the mock terminal’s Claude Code', () => {
  it('types what a bracketed paste holds into its box, lines and all', async () => {
    const claude = await started();
    claude.write(paste('fix the login'));
    expect(boxOf(claude)).toEqual(['> fix the login']);
    claude.write(paste('\nthen run the tests'));
    expect(boxOf(claude)).toEqual(['> fix the login', '  then run the tests']);
  });

  it('attaches a pasted image path as the CLI’s marker', async () => {
    const claude = await started();
    claude.write(paste('/home/claude1/.cache/cm/s-1-images/a.png'));
    claude.write(paste('/home/claude1/.cache/cm/s-1-images/b.webp'));
    claude.write(paste(' 這兩張圖'));
    expect(boxOf(claude)).toEqual(['> [Image #1] [Image #2]  這兩張圖']);
  });

  it('walks its permission modes with Shift+Tab, and says each in its footer', async () => {
    const claude = await started();
    expect(modeOf(claude)).toBe('default');
    expect(shown(claude)).toContain('? for shortcuts');
    const footers = [
      '⏵⏵ accept edits on (shift+tab to cycle)',
      '⏸ plan mode on (shift+tab to cycle)',
      '⏵⏵ auto mode on (shift+tab to cycle)',
      '? for shortcuts',
    ];
    const modes: unknown[] = [];
    for (const footer of footers) {
      claude.write(SHIFT_TAB);
      expect(screenTail(renderScreen(claude.screen()), 1)).toBe(`  ${footer}`);
      modes.push(modeOf(claude));
    }
    expect(modes).toEqual(['acceptEdits', 'plan', 'auto', 'default']);
  });

  it('keeps what is typed when the mode changes', async () => {
    const claude = await started();
    claude.write(paste('half a thought'));
    claude.write(SHIFT_TAB);
    expect(boxOf(claude)).toEqual(['> half a thought']);
    expect(modeOf(claude)).toBe('acceptEdits');
  });

  it('starts in the mode its command line asks for', async () => {
    expect(modeOf(await started(['--permission-mode', 'plan']))).toBe('plan');
    expect(modeOf(await started(['--permission-mode', 'acceptEdits']))).toBe('acceptEdits');
    expect(modeOf(await started(['--permission-mode', 'default']))).toBe('default');
    expect(modeOf(await started(['--permission-mode', 'manual']))).toBe('default');
  });

  it('cycles through full access only when it was launched with it', async () => {
    const claude = await started(['--dangerously-skip-permissions']);
    expect(modeOf(claude)).toBe('bypass');
    const modes: unknown[] = [];
    for (let press = 0; press < 5; press += 1) {
      claude.write(SHIFT_TAB);
      modes.push(modeOf(claude));
    }
    expect(modes).toEqual(['default', 'acceptEdits', 'plan', 'auto', 'bypass']);
  });

  it('draws a stand-in rewind menu for /rewind, which Enter or Esc closes', async () => {
    const claude = await started();
    for (const prompt of ['排版', '再排一次版，這次標題短一點']) {
      claude.write(paste(prompt));
      claude.write('\r');
      await vi.advanceTimersByTimeAsync(5000);
    }

    claude.write(paste('/rewind'));
    claude.write('\r');
    const menu = shown(claude);
    for (const line of [
      'Rewind',
      '排版',
      '再排一次版，這次標題短一點',
      '(current)',
      '❯ 1. Restore code and conversation',
      '2. Restore conversation',
      '3. Restore code',
      '4. Never mind',
      'Enter to continue · Esc to exit',
    ]) {
      expect(menu).toContain(line);
    }
    // No footer while the menu is up: the app presses no Shift+Tab into it.
    expect(modeOf(claude)).toBeNull();

    claude.write('\x1b[B');
    expect(shown(claude)).toContain('❯ 2. Restore conversation');
    claude.write('\x1b');
    expect(shown(claude)).not.toContain('Restore conversation');
    expect(boxOf(claude)).toEqual(['> Try "how does <filepath> work?"']);
    expect(modeOf(claude)).toBe('default');

    claude.write(paste('/rewind'));
    claude.write('\r');
    claude.write('\r');
    expect(shown(claude)).toContain('Nothing was restored');
    expect(shown(claude)).not.toContain('Restore code and conversation');
    expect(modeOf(claude)).toBe('default');
  });

  it('still opens /model for the app to read, and closes it on Esc', async () => {
    const claude = await started();
    claude.write(paste('/model'));
    claude.write('\r');
    const dialog = shown(claude);
    for (const name of ['Select model', 'Opus 5.5', 'Sonnet 5.5', 'Fable 5.2', 'Haiku 5.5']) {
      expect(dialog).toContain(name);
    }
    expect(modeOf(claude)).toBeNull();
    claude.write('\x1b');
    expect(shown(claude)).not.toContain('Select model');
    expect(shown(claude)).toContain('Kept model as Opus 5.5 (default)');
    expect(modeOf(claude)).toBe('default');
  });

  it('lists the prompts typed at the terminal in the rewind menu too', async () => {
    const claude = await started();
    claude.write(paste('look at the folder'));
    claude.write('\r');
    await vi.advanceTimersByTimeAsync(5000);
    claude.write(paste('/rewind'));
    claude.write('\r');
    expect(shown(claude)).toContain('   look at the folder');
  });
});
