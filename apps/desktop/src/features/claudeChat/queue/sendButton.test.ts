import { describe, expect, it } from 'vitest';
import { type ChatState, INITIAL_CHAT, type QueuedPrompt } from '../chatModel';
import { sendButtonOf } from './sendButton';

const entry = (id: string, state: QueuedPrompt['state']): QueuedPrompt => ({
  id,
  text: id,
  images: [],
  state,
});
const chat = (change: Partial<ChatState>): ChatState => ({ ...INITIAL_CHAT, ...change });
const usageLimit = { window: 'five_hour', resetsAt: 1_000 };

describe('the button that sends what waits', () => {
  it('is none for what goes by itself, or when nothing waits', () => {
    const waiting = [entry('one', 'waiting'), entry('two', 'waiting')];
    expect(sendButtonOf(chat({ waiting }))).toBeNull();
    expect(sendButtonOf(chat({}))).toBeNull();
    expect(sendButtonOf(undefined)).toBeNull();
  });

  it('is the one the list of what waits shows', () => {
    const waiting = [entry('one', 'failed'), entry('two', 'waiting')];
    expect(sendButtonOf(chat({ waiting }))).toBe('retry');
    expect(sendButtonOf(chat({ waiting, usageLimit }))).toBe('sendNow');
    // A command goes ahead of what waits for the person.
    const behind = [entry('/compact', 'waiting'), ...waiting];
    expect(sendButtonOf(chat({ waiting: behind }))).toBe('retry');
    expect(sendButtonOf(chat({ waiting: behind, usageLimit }))).toBe('sendNow');
  });
});
