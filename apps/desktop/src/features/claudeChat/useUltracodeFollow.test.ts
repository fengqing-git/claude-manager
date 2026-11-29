import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from './chatStore';
import type { ChatEvent } from './protocol';
import { switchUltracode } from './ultracodeControl';
import { useUltracodeFollow } from './useUltracodeFollow';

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

const chat = () => useChatStore.getState().chats[TAB];
const hear = (event: ChatEvent) =>
  act(() => useChatStore.getState().receive(TAB, { type: 'event', event }));
const typed = (args: string) => hear({ kind: 'command_output', name: 'effort', args, text: '' });
const pass = (milliseconds: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(milliseconds);
  });

describe('useUltracodeFollow', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    mocks.readTerminalTail.mockReset();
    mocks.readTerminalTail.mockReturnValue('');
    const store = useChatStore.getState();
    store.begin(TAB);
    store.activate(TAB, '2.1.325', 'claude-opus-5-5', 'xhigh');
    renderHook(() => useUltracodeFollow(TAB));
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  const giveUp = async (isOn: boolean) => {
    const switching = switchUltracode(TAB, isOn);
    await pass(121_000);
    await expect(switching).resolves.toEqual({ status: 'unconfirmed' });
  };

  describe('after a switch gave up', () => {
    it('follows the CLI when the command runs after all', async () => {
      await giveUp(true);
      expect(chat()?.isUltracode).toBe(false);
      mocks.readTerminalTail.mockReturnValue(`  ⎿  ${ON}\n`);
      typed('ultracode on');
      hear({ kind: 'ultracode', isOn: true, text: '' });
      await pass(100);
      expect(chat()).toMatchObject({ isUltracode: true, ultracodeUnanswered: 0 });
      expect(chat()?.items).toHaveLength(0);
    });

    it('follows it the other way too', async () => {
      useChatStore.getState().setUltracode(TAB, true);
      await giveUp(false);
      expect(chat()?.isUltracode).toBe(true);
      typed('ultracode off');
      hear({ kind: 'ultracode', isOn: false, text: '' });
      await pass(500);
      expect(chat()?.isUltracode).toBe(true);
      mocks.readTerminalTail.mockReturnValue(`${ON}\n${OFF}\n`);
      await pass(100);
      expect(chat()?.isUltracode).toBe(false);
      expect(chat()?.items).toHaveLength(0);
    });

    it('takes the reply’s own words when it has them', async () => {
      await giveUp(true);
      hear({ kind: 'ultracode', isOn: true, text: ON });
      await pass(0);
      expect(chat()?.isUltracode).toBe(true);
    });

    it('stays as it was on a refusal, in the reply or on screen', async () => {
      await giveUp(true);
      hear({ kind: 'ultracode', isOn: true, text: NEEDS });
      await pass(4000);
      expect(chat()?.isUltracode).toBe(false);
      await giveUp(true);
      mocks.readTerminalTail.mockReturnValue(NEEDS);
      hear({ kind: 'ultracode', isOn: true, text: '' });
      await pass(4000);
      expect(chat()?.isUltracode).toBe(false);
    });

    it('stops looking after a few seconds, claiming nothing', async () => {
      await giveUp(true);
      mocks.readTerminalTail.mockReturnValue(OFF);
      hear({ kind: 'ultracode', isOn: true, text: '' });
      await pass(3200);
      const reads = mocks.readTerminalTail.mock.calls.length;
      await pass(5000);
      expect(mocks.readTerminalTail.mock.calls.length).toBe(reads);
      expect(chat()?.isUltracode).toBe(false);
    });
  });

  describe('while a switch is waiting', () => {
    it('leaves its answer to it', async () => {
      const switching = switchUltracode(TAB, true);
      mocks.readTerminalTail.mockClear();
      hear({ kind: 'ultracode', isOn: false, text: OFF });
      expect(chat()?.isUltracode).toBe(false);
      useChatStore.getState().setUltracode(TAB, true);
      await pass(0);
      expect(chat()?.isUltracode).toBe(true);
      hear({ kind: 'ultracode', isOn: true, text: ON });
      await pass(100);
      await expect(switching).resolves.toEqual({ status: 'done' });
    });
  });

  describe('when the person typed `/effort` in the terminal', () => {
    it('follows `on`, drawn just after the report', async () => {
      typed('ultracode on');
      expect(chat()?.isUltracode).toBe(false);
      await pass(300);
      mocks.readTerminalTail.mockReturnValue(ON);
      await pass(100);
      expect(chat()?.isUltracode).toBe(true);
      expect(chat()?.items).toHaveLength(1);
    });

    it('follows `off`', async () => {
      useChatStore.getState().setUltracode(TAB, true);
      mocks.readTerminalTail.mockReturnValue(`${ON}\n${OFF}\n`);
      typed('ultracode off');
      await pass(0);
      expect(chat()?.isUltracode).toBe(false);
    });

    it('does not go by an older line of the other direction', async () => {
      useChatStore.getState().setUltracode(TAB, true);
      mocks.readTerminalTail.mockReturnValue(ON);
      typed('ultracode off');
      await pass(4000);
      expect(chat()?.isUltracode).toBe(true);
    });

    it('does nothing for another level', async () => {
      mocks.readTerminalTail.mockReturnValue(ON);
      typed('high');
      await pass(4000);
      expect(chat()?.isUltracode).toBe(false);
    });

    it('goes by the last line when the plugin does not report the arguments', async () => {
      typed('');
      await pass(300);
      expect(chat()?.isUltracode).toBe(false);
      mocks.readTerminalTail.mockReturnValue(ON);
      await pass(100);
      expect(chat()?.isUltracode).toBe(true);
      mocks.readTerminalTail.mockReturnValue(`${ON}\n${OFF}`);
      await pass(100);
      expect(chat()?.isUltracode).toBe(false);
    });

    it('stops with the session', async () => {
      typed('ultracode on');
      act(() => useChatStore.getState().fallBack(TAB, 'bridge_ended'));
      mocks.readTerminalTail.mockReturnValue(ON);
      await pass(500);
      expect(chat()?.isUltracode).toBe(false);
    });
  });
});
