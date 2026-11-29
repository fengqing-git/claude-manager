import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  confirmEffortChange,
  dialogAtBottom,
  effortDecision,
  modelDecision,
  showAnyDialog,
  watchDialogs,
} from './terminalConfirm';

const terminal = vi.hoisted(() => ({ screen: '', input: [] as string[], shown: [] as string[] }));

vi.mock('@/features/terminal/terminalRegistry', () => ({
  readTerminalTail: () => terminal.screen,
  inputTerminal: (_tabId: string, data: string) => terminal.input.push(data),
}));
vi.mock('./bridgeSession', () => ({
  showChatPane: (_tabId: string, pane: string) => terminal.shown.push(pane),
}));

const RULE = ` ${'─'.repeat(120)}`;
const PROMPT = [RULE, ' ❯ ', RULE, ' ⏵⏵ auto mode on (shift+tab to cycle) · ◉ xhigh · /effort'];

/** The CLI's dialog as 2.1.327 draws it, under the rule, at the bottom of the terminal. */
const effortDialog = (level: string) => [
  ' ⎿  OK',
  '',
  RULE,
  ' Change effort level?',
  ' Your next response will be slower and use more tokens',
  '',
  ' This conversation is cached for the current effort level. Switching to',
  ` ${level} means the full history gets re-read.`,
  '',
  ` ❯ 1. Yes, switch to ${level}`,
  '   2. No, go back',
  '',
  ' Enter to confirm · Esc to cancel',
  '',
];

const permission = [
  RULE,
  ' Bash command',
  '   rm -rf build',
  ' Do you want to proceed?',
  ' ❯ 1. Yes',
  "   2. Yes, and don't ask again for rm commands in this folder",
  '   3. No, and tell Claude what to do differently',
  '',
  ' Enter to confirm · Esc to cancel',
];

/** What Claude wrote when asked to quote the dialog: the same words, above the prompt box. */
const quoted = [
  ' ● The dialog reads:',
  '   Change effort level?',
  '   ❯ 1. Yes, switch to low',
  '     2. No, go back',
  '   Enter to confirm · Esc to cancel',
  '',
  ...PROMPT,
];

const show = (rows: readonly string[]) => {
  terminal.screen = rows.join('\n');
};

beforeEach(() => {
  vi.useFakeTimers();
  show(PROMPT);
  terminal.input = [];
  terminal.shown = [];
});

afterEach(() => {
  vi.useRealTimers();
});

describe('dialogAtBottom', () => {
  it('reads the dialog the terminal ends with, from under the rule to its footer', () => {
    expect(dialogAtBottom(effortDialog('low').join('\n'))).toEqual([
      'Change effort level?',
      'Your next response will be slower and use more tokens',
      'This conversation is cached for the current effort level. Switching to',
      'low means the full history gets re-read.',
      '❯ 1. Yes, switch to low',
      '2. No, go back',
    ]);
  });

  it('reads a footer the terminal wrapped', () => {
    const rows = effortDialog('low');
    rows.splice(-2, 1, ' Enter to confirm ·', ' Esc to cancel');
    expect(dialogAtBottom(rows.join('\n'))?.[0]).toBe('Change effort level?');
  });

  it('finds none when the terminal ends with the prompt box, whatever is quoted above it', () => {
    expect(dialogAtBottom(quoted.join('\n'))).toBeNull();
    expect(dialogAtBottom(PROMPT.join('\n'))).toBeNull();
  });

  it('finds none in a footer with no rule above it within reach', () => {
    const rows = [
      'Change effort level?',
      ...Array(20).fill('text'),
      'Enter to confirm · Esc to cancel',
    ];
    expect(dialogAtBottom(rows.join('\n'))).toBeNull();
  });
});

describe('effortDecision', () => {
  const dialogOf = (rows: readonly string[]) => dialogAtBottom(rows.join('\n')) ?? [];

  it('answers the CLI’s confirmation of exactly the level asked for', () => {
    expect(effortDecision(dialogOf(effortDialog('xhigh')), 'xhigh')).toBe('confirm');
  });

  it('shows the terminal for the same dialog worded otherwise, or for another level', () => {
    const reworded = effortDialog('low').map((row) => row.replace('Yes, switch to', 'Switch to'));
    expect(effortDecision(dialogOf(reworded), 'low')).toBe('show');
    expect(effortDecision(dialogOf(effortDialog('high')), 'low')).toBe('show');
    const wrapped = effortDialog('xhigh').map((row) =>
      row === ' ❯ 1. Yes, switch to xhigh' ? ' ❯ 1. Yes, switch to\n   xhigh' : row,
    );
    expect(effortDecision(dialogOf(wrapped.join('\n').split('\n')), 'xhigh')).toBe('show');
  });

  it('leaves a permission request alone', () => {
    expect(effortDecision(dialogOf(permission), 'low')).toBeNull();
  });
});

describe('confirmEffortChange', () => {
  it('answers option 1 once, for a dialog that opened after the switch went out', () => {
    const watch = confirmEffortChange('tab', 'low');
    vi.advanceTimersByTime(300);
    expect(terminal.input).toEqual([]);
    show(effortDialog('low'));
    vi.advanceTimersByTime(100);
    expect(terminal.input).toEqual(['1']);
    // Still drawn a moment longer: answered once all the same.
    vi.advanceTimersByTime(500);
    expect(terminal.input).toEqual(['1']);
    expect(terminal.shown).toEqual([]);
    expect(watch.stop()).toBe('confirm');
  });

  it('types nothing at all as it starts, and nothing for words quoted above the prompt box', () => {
    show(quoted);
    const watch = confirmEffortChange('tab', 'low');
    expect(terminal.input).toEqual([]);
    vi.advanceTimersByTime(1000);
    expect(terminal.input).toEqual([]);
    expect(watch.stop()).toBeNull();
  });

  it('leaves a dialog already open as it starts to its owner, and answers its own after', () => {
    show(effortDialog('low'));
    const watch = confirmEffortChange('tab', 'low');
    vi.advanceTimersByTime(1000);
    expect(terminal.input).toEqual([]);
    show(PROMPT);
    vi.advanceTimersByTime(100);
    show(effortDialog('low'));
    vi.advanceTimersByTime(100);
    expect(terminal.input).toEqual(['1']);
    watch.stop();
  });

  it('never answers a permission request, nor shows the terminal for it', () => {
    const watch = confirmEffortChange('tab', 'low');
    show(permission);
    vi.advanceTimersByTime(1000);
    expect(terminal.input).toEqual([]);
    expect(terminal.shown).toEqual([]);
    expect(watch.stop()).toBeNull();
  });

  it('shows the terminal for an effort dialog it does not know, and types nothing', () => {
    const watch = confirmEffortChange('tab', 'low');
    show(effortDialog('low').map((row) => row.replace('Yes, switch to low', 'Yes, use low')));
    vi.advanceTimersByTime(300);
    expect(terminal.input).toEqual([]);
    expect(terminal.shown).toEqual(['terminal']);
    expect(watch.stop()).toBe('show');
  });

  it('looks no more once stopped', () => {
    const watch = confirmEffortChange('tab', 'max');
    watch.stop();
    show(effortDialog('max'));
    vi.advanceTimersByTime(1000);
    expect(terminal.input).toEqual([]);
  });
});

describe('the other switches', () => {
  const modelDialog = [
    RULE,
    ' Switch model?',
    ' Your next response will be slower and use more tokens',
    ' ❯ 1. Yes, switch to Sonnet 5.5',
    '   2. No, go back',
    ' Enter to confirm · Esc to cancel',
  ];

  it('shows the terminal for a model switch a hook asked about, and types nothing', () => {
    const watch = watchDialogs('tab', modelDecision);
    show(modelDialog);
    vi.advanceTimersByTime(100);
    expect(terminal.shown).toEqual(['terminal']);
    expect(terminal.input).toEqual([]);
    expect(watch.stop()).toBe('show');
  });

  it('shows the terminal for whatever the CLI asks while fast mode switches', () => {
    const watch = watchDialogs('tab', showAnyDialog);
    show(modelDialog);
    vi.advanceTimersByTime(100);
    expect(terminal.shown).toEqual(['terminal']);
    expect(terminal.input).toEqual([]);
    watch.stop();
  });
});
