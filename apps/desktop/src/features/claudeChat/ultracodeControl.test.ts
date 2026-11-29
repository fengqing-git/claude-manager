import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from './chatStore';
import { parseUltracodeOutcome, switchUltracode } from './ultracodeControl';

const mocks = vi.hoisted(() => ({
  readTerminalTail: vi.fn(() => ''),
  requestUltracode: vi.fn(),
}));

vi.mock('@/features/terminal/terminalRegistry', () => ({
  readTerminalTail: mocks.readTerminalTail,
}));
vi.mock('./bridgeSession', () => ({ requestUltracode: mocks.requestUltracode }));

const TAB = 'tab';
const ON = 'Ultracode on (this session only): dynamic workflows on every task. Effort stays xhigh.';
const OFF = 'Ultracode off. Effort stays xhigh.';
const NEEDS = 'Ultracode needs dynamic workflows enabled in /config.';
const UNAVAILABLE = 'Ultracode isn’t available on Haiku 5.5.';

describe('parseUltracodeOutcome', () => {
  it('reads the CLI’s exact messages', () => {
    expect(parseUltracodeOutcome(ON)).toEqual({ kind: 'on' });
    expect(parseUltracodeOutcome(OFF)).toEqual({ kind: 'off' });
  });

  it('reads them where the terminal drew them, wrapped', () => {
    const screen = [
      '❯ /effort ultracode on',
      '  ⎿  Ultracode on',
      '     (this session',
      '     only): dynamic workflows on every task.',
      '',
      '╭───╮',
    ].join('\n');
    expect(parseUltracodeOutcome(screen)).toEqual({ kind: 'on' });
    expect(parseUltracodeOutcome('  ⎿  Ultracode\n     off.\n')).toEqual({ kind: 'off' });
  });

  it('reads both refusals with their sentence, and nothing past it', () => {
    expect(parseUltracodeOutcome(`  ⎿  ${NEEDS} Run it again.\n`)).toEqual({
      kind: 'refused',
      sentence: NEEDS,
    });
    expect(parseUltracodeOutcome(`  ⎿  ${UNAVAILABLE}\n\n❯ `)).toEqual({
      kind: 'refused',
      sentence: UNAVAILABLE,
    });
    expect(parseUltracodeOutcome("Ultracode isn't available on Opus 4.8. Try another.")).toEqual({
      kind: 'refused',
      sentence: "Ultracode isn't available on Opus 4.8.",
    });
  });

  it('joins a refusal the terminal wrapped', () => {
    expect(
      parseUltracodeOutcome('  ⎿  Ultracode needs dynamic\n     workflows enabled.\n'),
    ).toEqual({ kind: 'refused', sentence: 'Ultracode needs dynamic workflows enabled.' });
  });

  it('stops a refusal with no full stop where the CLI’s frame begins', () => {
    expect(parseUltracodeOutcome('Ultracode isn’t available on this plan\n╭──╮')).toEqual({
      kind: 'refused',
      sentence: 'Ultracode isn’t available on this plan',
    });
  });

  it('keeps a sentence that never ends to a sane length', () => {
    const outcome = parseUltracodeOutcome(`Ultracode needs ${'x'.repeat(5000)}`);
    expect(outcome?.kind === 'refused' && outcome.sentence.length).toBe(300);
  });

  it('takes the last one', () => {
    expect(parseUltracodeOutcome(`${ON}\n${OFF}`)).toEqual({ kind: 'off' });
    expect(parseUltracodeOutcome(`${OFF}\n${ON}`)).toEqual({ kind: 'on' });
    expect(parseUltracodeOutcome(`${NEEDS}\n${ON}`)).toEqual({ kind: 'on' });
    expect(parseUltracodeOutcome(`${ON}\n${UNAVAILABLE}`)).toEqual({
      kind: 'refused',
      sentence: UNAVAILABLE,
    });
  });

  it('does not take the command itself, or other talk of it, for an outcome', () => {
    for (const screen of [
      '',
      '❯ /effort ultracode on',
      '❯ /effort ultracode off',
      'Ultracode on every task would be costly',
      'Ultracode off the table',
    ]) {
      expect(parseUltracodeOutcome(screen), screen).toBeNull();
    }
  });
});

describe('switchUltracode', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    mocks.requestUltracode.mockClear();
    mocks.readTerminalTail.mockReset();
    mocks.readTerminalTail.mockReturnValue('');
    const store = useChatStore.getState();
    store.begin(TAB);
    store.activate(TAB, '2.1.325', 'claude-opus-5-5', 'xhigh');
    store.showPane(TAB, 'chat');
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  const chat = () => useChatStore.getState().chats[TAB];
  const reply = (isOn: boolean, text = '') =>
    useChatStore
      .getState()
      .receive(TAB, { type: 'event', event: { kind: 'ultracode', isOn, text } });
  const settled = (result: Promise<unknown>) => {
    let isSettled = false;
    void result.finally(() => {
      isSettled = true;
    });
    return () => isSettled;
  };

  it('asks once and takes the reply’s text', async () => {
    const switching = switchUltracode(TAB, true);
    expect(chat()?.isSwitchingUltracode).toBe(true);
    expect(chat()?.isUltracode).toBe(false);
    reply(true, ON);
    await vi.advanceTimersByTimeAsync(100);
    await expect(switching).resolves.toEqual({ status: 'done' });
    expect(mocks.requestUltracode.mock.calls).toEqual([[TAB, true]]);
    expect(chat()).toMatchObject({ isUltracode: true, isSwitchingUltracode: false });
  });

  it('switches off too', async () => {
    useChatStore.getState().setUltracode(TAB, true);
    const switching = switchUltracode(TAB, false);
    reply(false, OFF);
    await vi.advanceTimersByTimeAsync(100);
    await expect(switching).resolves.toEqual({ status: 'done' });
    expect(mocks.requestUltracode.mock.calls).toEqual([[TAB, false]]);
    expect(chat()?.isUltracode).toBe(false);
  });

  it('does not take an empty reply for an outcome: the screen has to say', async () => {
    const switching = switchUltracode(TAB, true);
    reply(true);
    await vi.advanceTimersByTimeAsync(500);
    expect(chat()?.isUltracode).toBe(false);
    expect(chat()?.isSwitchingUltracode).toBe(true);
    mocks.readTerminalTail.mockReturnValue(`  ⎿  ${ON}\n`);
    await vi.advanceTimersByTimeAsync(100);
    await expect(switching).resolves.toEqual({ status: 'done' });
    expect(chat()?.isUltracode).toBe(true);
  });

  it('looks at the screen when the reply is an error it cannot read', async () => {
    const switching = switchUltracode(TAB, true);
    reply(true, 'Error: something broke');
    mocks.readTerminalTail.mockReturnValue(ON);
    await vi.advanceTimersByTimeAsync(100);
    await expect(switching).resolves.toEqual({ status: 'done' });
  });

  it('believes the screen when no reply ever comes', async () => {
    const switching = switchUltracode(TAB, true);
    mocks.readTerminalTail.mockReturnValue(ON);
    await vi.advanceTimersByTimeAsync(10_100);
    await expect(switching).resolves.toEqual({ status: 'done' });
    expect(chat()?.isUltracode).toBe(true);
  });

  it('does not count an earlier line still on screen, in either direction', async () => {
    for (const [isOn, line] of [
      [true, ON],
      [false, OFF],
    ] as const) {
      mocks.readTerminalTail.mockReturnValue(`${line}\n`);
      useChatStore.getState().setUltracode(TAB, !isOn);
      const switching = switchUltracode(TAB, isOn);
      reply(isOn);
      await vi.advanceTimersByTimeAsync(4000);
      await expect(switching).resolves.toEqual({ status: 'failed', refusal: null });
      expect(chat()?.isUltracode).toBe(!isOn);
    }
  });

  it('counts the same words drawn again', async () => {
    mocks.readTerminalTail.mockReturnValue(`${ON}\n`);
    const switching = switchUltracode(TAB, true);
    reply(true);
    await vi.advanceTimersByTimeAsync(500);
    expect(chat()?.isSwitchingUltracode).toBe(true);
    mocks.readTerminalTail.mockReturnValue(`${ON}\n${ON}\n`);
    await vi.advanceTimersByTimeAsync(100);
    await expect(switching).resolves.toEqual({ status: 'done' });
    expect(chat()?.isUltracode).toBe(true);
  });

  it('counts a change of words even when the earlier line has scrolled away', async () => {
    useChatStore.getState().setUltracode(TAB, true);
    mocks.readTerminalTail.mockReturnValue(`${ON}\n`);
    const switching = switchUltracode(TAB, false);
    reply(false);
    mocks.readTerminalTail.mockReturnValue(`${OFF}\n`);
    await vi.advanceTimersByTimeAsync(100);
    await expect(switching).resolves.toEqual({ status: 'done' });
    expect(chat()?.isUltracode).toBe(false);
  });

  it('does not report an earlier refusal again, and does not let it hide a success', async () => {
    mocks.readTerminalTail.mockReturnValue(`${NEEDS}\n`);
    const stale = switchUltracode(TAB, true);
    reply(true);
    await vi.advanceTimersByTimeAsync(4000);
    await expect(stale).resolves.toEqual({ status: 'failed', refusal: null });

    const fresh = switchUltracode(TAB, true);
    reply(true);
    mocks.readTerminalTail.mockReturnValue(`${NEEDS}\n${ON}\n`);
    await vi.advanceTimersByTimeAsync(100);
    await expect(fresh).resolves.toEqual({ status: 'done' });
    expect(chat()?.isUltracode).toBe(true);
  });

  it('says the CLI’s refusal, from the reply or the screen, and leaves the state', async () => {
    const replied = switchUltracode(TAB, true);
    reply(true, UNAVAILABLE);
    await vi.advanceTimersByTimeAsync(100);
    await expect(replied).resolves.toEqual({ status: 'failed', refusal: UNAVAILABLE });

    const drawn = switchUltracode(TAB, true);
    reply(true);
    mocks.readTerminalTail.mockReturnValue(`  ⎿  ${NEEDS}\n`);
    await vi.advanceTimersByTimeAsync(100);
    await expect(drawn).resolves.toEqual({ status: 'failed', refusal: NEEDS });

    const again = switchUltracode(TAB, true);
    reply(true);
    mocks.readTerminalTail.mockReturnValue(`  ⎿  ${NEEDS}\n  ⎿  ${NEEDS}\n`);
    await vi.advanceTimersByTimeAsync(100);
    await expect(again).resolves.toEqual({ status: 'failed', refusal: NEEDS });

    expect(chat()).toMatchObject({ isUltracode: false, isSwitchingUltracode: false });
  });

  it('does not call it a failure while the CLI has yet to answer, and claims nothing', async () => {
    const switching = switchUltracode(TAB, true);
    const isSettled = settled(switching);
    await vi.advanceTimersByTimeAsync(119_000);
    expect(isSettled()).toBe(false);
    expect(chat()?.isSwitchingUltracode).toBe(true);
    await vi.advanceTimersByTimeAsync(2000);
    await expect(switching).resolves.toEqual({ status: 'unconfirmed' });
    expect(chat()).toMatchObject({
      isUltracode: false,
      isSwitchingUltracode: false,
      ultracodeUnanswered: 1,
    });
  });

  it('takes an answer that was long in coming', async () => {
    const switching = switchUltracode(TAB, true);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(chat()?.ultracodeUnanswered).toBe(1);
    reply(true);
    mocks.readTerminalTail.mockReturnValue(ON);
    await vi.advanceTimersByTimeAsync(100);
    await expect(switching).resolves.toEqual({ status: 'done' });
    expect(chat()).toMatchObject({ isUltracode: true, ultracodeUnanswered: 0 });
  });

  it('does not stop at a line of the other direction before the answer', async () => {
    const switching = switchUltracode(TAB, true);
    const isSettled = settled(switching);
    mocks.readTerminalTail.mockReturnValue(OFF);
    await vi.advanceTimersByTimeAsync(5000);
    expect(isSettled()).toBe(false);
    mocks.readTerminalTail.mockReturnValue(`${OFF}\n${ON}`);
    await vi.advanceTimersByTimeAsync(100);
    await expect(switching).resolves.toEqual({ status: 'done' });
  });

  it('gives up without an answer whatever line of the other direction is there', async () => {
    const switching = switchUltracode(TAB, true);
    mocks.readTerminalTail.mockReturnValue(OFF);
    await vi.advanceTimersByTimeAsync(121_000);
    await expect(switching).resolves.toEqual({ status: 'unconfirmed' });
  });

  it('gives up a few seconds after a reply the screen never backs', async () => {
    const switching = switchUltracode(TAB, true);
    const isSettled = settled(switching);
    await vi.advanceTimersByTimeAsync(200);
    reply(true);
    await vi.advanceTimersByTimeAsync(2000);
    expect(isSettled()).toBe(false);
    await vi.advanceTimersByTimeAsync(1500);
    await expect(switching).resolves.toEqual({ status: 'failed', refusal: null });
    expect(chat()?.isUltracode).toBe(false);
  });

  it('keeps waiting while a turn holds the command back', async () => {
    const switching = switchUltracode(TAB, true);
    const isSettled = settled(switching);
    useChatStore
      .getState()
      .receive(TAB, { type: 'event', event: { kind: 'turn_start', turn: 't' } });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(isSettled()).toBe(false);
    useChatStore.getState().receive(TAB, {
      type: 'event',
      event: { kind: 'turn_end', turn: 't', reason: 'answer', detail: '' },
    });
    reply(true, ON);
    await vi.advanceTimersByTimeAsync(100);
    await expect(switching).resolves.toEqual({ status: 'done' });
  });

  it('keeps waiting when a turn starts only after a long wait', async () => {
    const switching = switchUltracode(TAB, true);
    const isSettled = settled(switching);
    await vi.advanceTimersByTimeAsync(100_000);
    useChatStore
      .getState()
      .receive(TAB, { type: 'event', event: { kind: 'turn_start', turn: 't' } });
    await vi.advanceTimersByTimeAsync(300_000);
    expect(isSettled()).toBe(false);
    useChatStore.getState().receive(TAB, {
      type: 'event',
      event: { kind: 'turn_end', turn: 't', reason: 'answer', detail: '' },
    });
    reply(true, ON);
    await vi.advanceTimersByTimeAsync(100);
    await expect(switching).resolves.toEqual({ status: 'done' });
  });

  it('keeps looking at the screen while a turn runs after the reply', async () => {
    const switching = switchUltracode(TAB, true);
    const isSettled = settled(switching);
    reply(true);
    await vi.advanceTimersByTimeAsync(100);
    useChatStore
      .getState()
      .receive(TAB, { type: 'event', event: { kind: 'turn_start', turn: 't' } });
    await vi.advanceTimersByTimeAsync(30_000);
    expect(isSettled()).toBe(false);
    mocks.readTerminalTail.mockReturnValue(ON);
    await vi.advanceTimersByTimeAsync(100);
    await expect(switching).resolves.toEqual({ status: 'done' });
  });

  it('runs one switch at a time per tab', async () => {
    const first = switchUltracode(TAB, true);
    await expect(switchUltracode(TAB, true)).resolves.toEqual({ status: 'busy' });
    await expect(switchUltracode(TAB, false)).resolves.toEqual({ status: 'busy' });
    expect(mocks.requestUltracode).toHaveBeenCalledTimes(1);
    reply(true, ON);
    await vi.advanceTimersByTimeAsync(100);
    await expect(first).resolves.toEqual({ status: 'done' });

    const next = switchUltracode(TAB, false);
    expect(mocks.requestUltracode).toHaveBeenCalledTimes(2);
    reply(false, OFF);
    await vi.advanceTimersByTimeAsync(100);
    await expect(next).resolves.toEqual({ status: 'done' });
  });

  it('does not take a reply from before, or one for the other direction', async () => {
    reply(true, ON);
    const switching = switchUltracode(TAB, true);
    await vi.advanceTimersByTimeAsync(200);
    expect(chat()?.isUltracode).toBe(false);
    reply(false, OFF);
    await vi.advanceTimersByTimeAsync(200);
    expect(chat()?.isUltracode).toBe(false);
    reply(true, ON);
    await vi.advanceTimersByTimeAsync(100);
    await expect(switching).resolves.toEqual({ status: 'done' });
    expect(chat()?.isUltracode).toBe(true);
  });

  it('follows what the CLI said when that is not what was asked, and calls it a failure', async () => {
    useChatStore.getState().setUltracode(TAB, true);
    const switching = switchUltracode(TAB, true);
    reply(true);
    mocks.readTerminalTail.mockReturnValue(OFF);
    await vi.advanceTimersByTimeAsync(4000);
    await expect(switching).resolves.toEqual({ status: 'failed', refusal: null });
    expect(chat()?.isUltracode).toBe(false);
  });

  it('fails at once where there is no session, and stops when it ends', async () => {
    await expect(switchUltracode('nowhere', true)).resolves.toEqual({
      status: 'failed',
      refusal: null,
    });
    const switching = switchUltracode(TAB, true);
    useChatStore.getState().fallBack(TAB, 'bridge_ended');
    await vi.advanceTimersByTimeAsync(100);
    await expect(switching).resolves.toEqual({ status: 'failed', refusal: null });
  });
});
