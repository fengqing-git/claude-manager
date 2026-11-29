import { describe, expect, it } from 'vitest';
import {
  applyBridgeMessage,
  type ChatItem,
  type ChatState,
  INITIAL_CHAT,
  seedHistory,
  titleOf,
} from './chatModel';
import type { BridgeMessage, ChatEvent } from './protocol';

const event = (value: ChatEvent): BridgeMessage => ({ type: 'event', event: value });
const play = (messages: BridgeMessage[], from: ChatState = INITIAL_CHAT) =>
  messages.reduce((state, message) => applyBridgeMessage(state, message, 1000), from);
const said = (text: string) => event({ kind: 'user', text, origin: 'box', images: 0 });

describe('what a conversation is called', () => {
  it('is its first message’s first line with words, spaces folded', () => {
    expect(titleOf('\n  Fix   the login\t error \nand the tests')).toBe('Fix the login error');
    expect(titleOf('   \n\t')).toBeNull();
    expect(titleOf('x'.repeat(300))).toHaveLength(120);
  });

  it('comes from the first message and stays when more are sent', () => {
    expect(play([]).title).toBeNull();
    const state = play([said('修正登入錯誤'), said('順便補測試')]);
    expect(state.title).toBe('修正登入錯誤');
  });

  it('waits for a message with words: an image alone names nothing', () => {
    expect(play([said('  ')]).title).toBeNull();
    expect(play([said('  '), said('看這張圖哪裡錯了')]).title).toBe('看這張圖哪裡錯了');
  });

  it('starts over with `/clear`, which starts another conversation', () => {
    const cleared = play([
      said('修正登入錯誤'),
      event({ kind: 'command_output', name: 'clear', args: '', text: '' }),
    ]);
    expect(cleared.title).toBeNull();
    expect(play([said('寫文件')], cleared).title).toBe('寫文件');
  });

  it('is a resumed conversation’s own first message, ahead of anything said since', () => {
    const past: ChatItem[] = [
      { kind: 'assistant', id: 'a0', text: 'Hello' },
      { kind: 'user', id: 'u1', text: 'Refactor the settings store', images: [] },
      { kind: 'user', id: 'u2', text: 'Also the tests', images: [] },
    ];
    const live = play([said('接著做')]);
    expect(seedHistory(live, past, false, false).title).toBe('Refactor the settings store');
    // A past with nothing the person said keeps what the tab already had.
    expect(seedHistory(live, [], false, false).title).toBe('接著做');
  });
});
