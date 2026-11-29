import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from './chatStore';
import { dialogClosed, parseModelDialog, readModelChoices } from './modelDialog';

const mocks = vi.hoisted(() => ({
  inputTerminal: vi.fn(),
  readTerminalTail: vi.fn(() => ''),
}));

vi.mock('@/features/terminal/terminalRegistry', () => mocks);

const TAB = 'tab';
const OPEN = '\u001b[200~/model\u001b[201~';
const SCREEN = [
  '❯ /model',
  '',
  ' Select model',
  ' Switch between Claude models. Your pick becomes the default for new sessions. For other/previous model names,',
  ' specify with --model.',
  '',
  ' ❯ 1. Default (recommended) ✔  Use the default model (currently Opus 5.5) · $4/$20 per Mtok',
  '   2. Opus                     Opus 5.5 · Best for everyday, complex tasks · $4/$20 per Mtok',
  '   3. Fable                    Fable 5.1 · Most capable for your hardest and longest-running tasks',
  '   4. Sonnet                   Sonnet 5.5 · Efficient for routine tasks · $2/$10 per Mtok',
  '   5. Haiku                    Haiku 5.5 · Fastest for quick answers · $0.10/$0.50 per Mtok ($0.50/$2.50 for',
  '                               prompts over 100k)',
  '',
  '   ◉ xHigh effort ←/→ to adjust',
  '',
  ' Enter to set as default · s to set this session only · Esc to cancel',
].join('\n');

describe('parseModelDialog', () => {
  it('reads the models, their versions and what they are for, without prices', () => {
    expect(parseModelDialog(SCREEN)).toEqual([
      { value: 'opus', name: 'Opus 5.5', description: 'Best for everyday, complex tasks' },
      {
        value: 'fable',
        name: 'Fable 5.1',
        description: 'Most capable for your hardest and longest-running tasks',
      },
      { value: 'sonnet', name: 'Sonnet 5.5', description: 'Efficient for routine tasks' },
      { value: 'haiku', name: 'Haiku 5.5', description: 'Fastest for quick answers' },
    ]);
  });

  it('reads the dialog of newer CLIs, which names each model and leaves out its alias', () => {
    const screen = [
      ' Select model',
      ' Switch between Claude models. Your pick becomes the default for new sessions. For',
      ' other/previous model names, specify with --model.',
      '',
      ' ❯ 1. Default (recommended) ✔  Opus 5.5 · Best for everyday, complex tasks',
      '   2. Opus 5.5                 For complex work and everyday tasks',
      '   3. Sonnet 5.5               Most efficient for simpler tasks',
      '   4. Fable 5.2                For your toughest challenges',
      '   5. Haiku 5.5                Fastest for quick answers · $0.10/$0.50 per Mtok',
      '   ▸  More models',
      '',
      ' ◐ Medium effort (default) ←/→ to adjust',
      '',
      ' Enter to set as default · s to use this session only · Esc to cancel',
    ].join('\n');
    expect(parseModelDialog(screen)).toEqual([
      { value: 'opus', name: 'Opus 5.5', description: 'For complex work and everyday tasks' },
      { value: 'sonnet', name: 'Sonnet 5.5', description: 'Most efficient for simpler tasks' },
      { value: 'fable', name: 'Fable 5.2', description: 'For your toughest challenges' },
      { value: 'haiku', name: 'Haiku 5.5', description: 'Fastest for quick answers' },
    ]);
  });

  it('keeps the first row of a family, a selected row and one without a description', () => {
    const screen = [
      'Select model',
      ' ❯ 2. Opus 5.5 ✔  Best',
      '   3. Opus 5 (1M context)   Long',
      '   4. Opus 5      Older',
      '   5. Haiku 5.5',
      '      ▸ wrapped notes do not join a row that ended',
    ].join('\n');
    expect(parseModelDialog(screen)).toEqual([
      { value: 'opus', name: 'Opus 5.5', description: 'Best' },
      { value: 'haiku', name: 'Haiku 5.5' },
    ]);
  });

  it('copes with the selected row, a check mark and tight columns', () => {
    const screen = 'Select model\n ❯ 2. Haiku ✔ Haiku 5.5 · Fast\n   3. Opus Opus 5.5';
    expect(parseModelDialog(screen)).toEqual([
      { value: 'haiku', name: 'Haiku 5.5', description: 'Fast' },
      { value: 'opus', name: 'Opus 5.5' },
    ]);
  });

  it('joins a description the terminal wrapped', () => {
    const screen = [
      'Select model',
      '   3. Fable    Fable 5.1 · Most capable for your hardest',
      '               and longest-running tasks',
      '  ◉ xHigh effort',
    ].join('\n');
    expect(parseModelDialog(screen)[0]?.description).toBe(
      'Most capable for your hardest and longest-running tasks',
    );
  });

  it('leaves out variants that are not models of their own', () => {
    const screen =
      'Select model\n  2. Opus (1M context)   Opus 5.5 · Long\n  3. Opus   Opus 5.5 · Best';
    expect(parseModelDialog(screen).map((row) => row.description)).toEqual(['Best']);
  });

  it('finds nothing where there is no dialog, or a changed one', () => {
    expect(parseModelDialog('❯ \n  1. Opus  Opus 5.5')).toEqual([]);
    expect(parseModelDialog('Select model\n  whatever this became')).toEqual([]);
  });
});

describe('readModelChoices', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    mocks.inputTerminal.mockClear();
    mocks.readTerminalTail.mockReset();
    mocks.readTerminalTail.mockReturnValue('');
    const store = useChatStore.getState();
    store.begin(TAB);
    store.activate(TAB, '2.1.325', 'claude-opus-5-5', 'high');
    store.showPane(TAB, 'chat');
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  const chat = () => useChatStore.getState().chats[TAB];

  it('opens /model, keeps what it says and cancels', async () => {
    mocks.readTerminalTail.mockReturnValue(SCREEN);
    const reading = readModelChoices(TAB);
    expect(chat()?.modelRead).toBe('reading');
    await vi.advanceTimersByTimeAsync(3000);
    await reading;
    expect(mocks.inputTerminal.mock.calls.map(([, data]) => data)).toEqual([OPEN, '\r', '\u001b']);
    expect(chat()?.modelChoices.map((row) => row.name)).toEqual([
      'Opus 5.5',
      'Fable 5.1',
      'Sonnet 5.5',
      'Haiku 5.5',
    ]);
  });

  it('never presses Esc when the dialog did not open: it would stop a running turn', async () => {
    const reading = readModelChoices(TAB);
    await vi.advanceTimersByTimeAsync(12_000);
    await reading;
    expect(mocks.inputTerminal.mock.calls.map(([, data]) => data)).toEqual([OPEN, '\r']);
    expect(chat()?.modelChoices).toEqual([]);
    expect(chat()?.modelRead).toBe('done');
  });

  it('stays out of the way once the person has started', async () => {
    const reading = readModelChoices(TAB);
    useChatStore.getState().addPrompt(TAB, 'hello');
    await vi.advanceTimersByTimeAsync(2000);
    await reading;
    expect(mocks.inputTerminal).not.toHaveBeenCalled();
    expect(chat()?.modelRead).toBe('done');
  });

  it('stays out of the terminal while the person is looking at it', async () => {
    useChatStore.getState().showPane(TAB, 'terminal');
    const reading = readModelChoices(TAB);
    await vi.advanceTimersByTimeAsync(2000);
    await reading;
    expect(mocks.inputTerminal).not.toHaveBeenCalled();
  });

  it('hides the command report its own cancel causes', async () => {
    mocks.readTerminalTail.mockReturnValue(SCREEN);
    const reading = readModelChoices(TAB);
    await vi.advanceTimersByTimeAsync(3000);
    await reading;
    useChatStore.getState().receive(TAB, {
      type: 'event',
      event: { kind: 'command_output', name: 'model', args: '', text: '' },
    });
    expect(chat()?.items).toEqual([]);
    expect(chat()?.modelRead).toBe('done');
    useChatStore.getState().receive(TAB, {
      type: 'event',
      event: { kind: 'command_output', name: 'model', args: '', text: '' },
    });
    expect(chat()?.items).toHaveLength(1);
  });

  it('stops waiting for that report after a while', async () => {
    mocks.readTerminalTail.mockReturnValue(SCREEN);
    const reading = readModelChoices(TAB);
    await vi.advanceTimersByTimeAsync(3000);
    await reading;
    expect(chat()?.modelRead).toBe('reading');
    await vi.advanceTimersByTimeAsync(6000);
    expect(chat()?.modelRead).toBe('done');
  });

  it('lets others wait until the dialog is closed', async () => {
    mocks.readTerminalTail.mockReturnValue(SCREEN);
    void readModelChoices(TAB);
    let isClosed = false;
    void dialogClosed(TAB).then(() => {
      isClosed = true;
    });
    await vi.advanceTimersByTimeAsync(500);
    expect(isClosed).toBe(false);
    await vi.advanceTimersByTimeAsync(3000);
    expect(isClosed).toBe(true);
  });
});
