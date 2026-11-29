import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { forgetChat } from './bridgeSession';
import { useChatStore } from './chatStore';
import {
  isDefaultStyle,
  NO_MODES,
  supportsFast,
  switchFast,
  switchOutputStyle,
} from './sessionModes';
import { openChatTab, type PlayedBridge, playBridge, settled } from './worktree/worktreeTestBridge';

const terminal = vi.hoisted(() => ({ screen: '' }));

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: (id: string) => forgetChat(id),
  readTerminalTail: () => terminal.screen,
  inputTerminal: () => {},
}));

let TAB = '';
let bridge: PlayedBridge;

const modes = () => useChatStore.getState().chats[TAB]?.modes ?? NO_MODES;

async function asked(type: string) {
  await vi.waitFor(() => expect(bridge.sent(type).length).toBeGreaterThan(0));
  return bridge.sent(type).at(-1);
}

async function answerFast(text: string, setting: boolean | null) {
  const command = await asked('set_fast');
  bridge.event({
    kind: 'fast',
    requestId: command?.requestId,
    isOn: command?.isOn,
    text,
    setting,
  });
  await settled();
}

async function answerStyle(current: string | null, text = '') {
  const command = await asked('set_output_style');
  bridge.event({
    kind: 'output_style',
    requestId: command?.requestId,
    name: command?.name,
    current,
    text,
  });
  await settled();
}

beforeEach(async () => {
  terminal.screen = '';
  TAB = openChatTab({}, '/work/modes');
  bridge = playBridge(TAB);
  bridge.hello();
  await settled();
});

afterEach(() => {
  vi.useRealTimers();
  forgetChat(TAB);
});

describe('which models and styles', () => {
  it('offers fast mode on Opus and Fable only', () => {
    expect(supportsFast('claude-opus-5-5')).toBe(true);
    expect(supportsFast('Fable 5.2')).toBe(true);
    expect(supportsFast('claude-sonnet-5')).toBe(false);
    expect(supportsFast(null)).toBe(false);
  });

  it('reads none and `default` in any case as the default style', () => {
    expect(isDefaultStyle(null)).toBe(true);
    expect(isDefaultStyle('Default')).toBe(true);
    expect(isDefaultStyle('Concise')).toBe(false);
  });

  it('asks for the modes as the session comes up', () => {
    expect(bridge.sent('read_modes')).toHaveLength(1);
  });
});

describe('switchFast', () => {
  it('is done when the CLI says the side asked for, and on in the menu', async () => {
    const switching = switchFast(TAB, true);
    expect(modes().isSwitchingFast).toBe(true);
    await answerFast('Fast mode ON', true);
    expect(await switching).toEqual({ status: 'done' });
    expect(bridge.sent('set_fast')[0]).toMatchObject({ isOn: true });
    expect(modes()).toMatchObject({ isFast: true, isSwitchingFast: false });
  });

  it('fails when the CLI says the other side, which the menu then shows', async () => {
    const switching = switchFast(TAB, true);
    await answerFast('Fast mode OFF', false);
    expect(await switching).toEqual({ status: 'failed', refusal: null });
    expect(modes().isFast).toBe(false);
  });

  it('fails with the first sentence of anything else the CLI said', async () => {
    const switching = switchFast(TAB, true);
    await answerFast('Fast mode requires usage credits. Add them in settings.', false);
    expect(await switching).toEqual({
      status: 'failed',
      refusal: 'Fast mode requires usage credits.',
    });
    expect(modes().isFast).toBeNull();
  });

  it('goes by the setting when the CLI said nothing', async () => {
    const switching = switchFast(TAB, false);
    await answerFast('', false);
    expect(await switching).toEqual({ status: 'done' });
    expect(modes().isFast).toBe(false);
  });

  it('then by new words in the terminal, within 3 s', async () => {
    terminal.screen = 'Fast mode OFF';
    const switching = switchFast(TAB, true);
    await answerFast('', null);
    terminal.screen = 'Fast mode OFF\n⎿ Fast mode ON';
    expect(await switching).toEqual({ status: 'done' });
    expect(modes().isFast).toBe(true);
  });

  it('then by a refusal the terminal drew, such as an organization turning fast mode off', async () => {
    terminal.screen = '❯ /fast on\n⎿ Fast mode unavailable: Fast mode requires credits. Try later';
    const switching = switchFast(TAB, true);
    await answerFast('', null);
    terminal.screen = `${terminal.screen}\n❯ /fast on\n⎿  Fast mode unavailable: Fast mode has been disabled by your organization`;
    expect(await switching).toEqual({
      status: 'failed',
      refusal: 'Fast mode unavailable: Fast mode has been disabled by your organization',
    });
    expect(modes().isFast).toBeNull();
  });

  it('is unconfirmed when nothing says what became of it', async () => {
    vi.useFakeTimers();
    terminal.screen = 'Fast mode ON';
    const switching = switchFast(TAB, true);
    await answerFast('', false);
    await vi.advanceTimersByTimeAsync(3100);
    expect(await switching).toEqual({ status: 'unconfirmed' });
    expect(modes()).toMatchObject({ isFast: null, isSwitchingFast: false });
  });

  it('is unconfirmed when no answer comes in 120 s', async () => {
    vi.useFakeTimers();
    const switching = switchFast(TAB, true);
    await vi.advanceTimersByTimeAsync(123_500);
    expect(await switching).toEqual({ status: 'unconfirmed' });
  });

  it('refuses a second switch while one runs', async () => {
    const first = switchFast(TAB, true);
    expect(await switchFast(TAB, false)).toEqual({ status: 'busy' });
    await answerFast('Fast mode ON', true);
    expect(await first).toEqual({ status: 'done' });
    expect(bridge.sent('set_fast')).toHaveLength(1);
  });

  it('takes an answer that came after the switch gave up as where the CLI stands', async () => {
    vi.useFakeTimers();
    const switching = switchFast(TAB, true);
    const command = await asked('set_fast');
    await vi.advanceTimersByTimeAsync(123_500);
    expect(await switching).toEqual({ status: 'unconfirmed' });
    bridge.event({
      kind: 'fast',
      requestId: command?.requestId,
      isOn: true,
      text: 'Fast mode ON',
      setting: true,
    });
    await settled();
    expect(modes().isFast).toBe(true);
  });

  it('follows a `/fast` the person typed in the terminal', async () => {
    bridge.event({
      kind: 'fast',
      requestId: null,
      isOn: true,
      text: 'Fast mode ON',
      setting: true,
    });
    await settled();
    expect(modes().isFast).toBe(true);
  });
});

describe('switchOutputStyle', () => {
  it('is done when the style in force is the one asked for, case aside', async () => {
    const switching = switchOutputStyle(TAB, 'concise');
    expect(modes().isSwitchingStyle).toBe(true);
    await answerStyle('Concise');
    expect(await switching).toEqual({ status: 'done' });
    expect(bridge.sent('set_output_style')[0]).toMatchObject({ name: 'concise' });
    expect(modes()).toMatchObject({ outputStyle: 'Concise', isSwitchingStyle: false });
  });

  it('is done going back to the default, which reads as none', async () => {
    const switching = switchOutputStyle(TAB, 'Default');
    await answerStyle(null);
    expect(await switching).toEqual({ status: 'done' });
    expect(modes().outputStyle).toBeNull();
  });

  it('fails with the CLI’s first sentence when another style is in force', async () => {
    const switching = switchOutputStyle(TAB, 'Learning');
    await answerStyle(null, 'Invalid output style: Learning. Pick another.');
    expect(await switching).toEqual({
      status: 'failed',
      refusal: 'Invalid output style: Learning.',
    });
  });

  it('is unconfirmed when no answer comes in 120 s', async () => {
    vi.useFakeTimers();
    const switching = switchOutputStyle(TAB, 'Concise');
    await vi.advanceTimersByTimeAsync(120_000);
    expect(await switching).toEqual({ status: 'unconfirmed' });
  });

  it('refuses a second switch while one runs', async () => {
    const first = switchOutputStyle(TAB, 'Concise');
    expect(await switchOutputStyle(TAB, 'Learning')).toEqual({ status: 'busy' });
    await answerStyle('Concise');
    expect(await first).toEqual({ status: 'done' });
  });
});
