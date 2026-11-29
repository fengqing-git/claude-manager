import { describe, expect, it } from 'vitest';
import { applyBridgeMessage, type ChatState, INITIAL_CHAT } from './chatModel';
import type { BridgeMessage, ChatEvent } from './protocol';

const event = (value: ChatEvent): BridgeMessage => ({ type: 'event', event: value });
const play = (messages: BridgeMessage[], from: ChatState = INITIAL_CHAT) =>
  messages.reduce((state, message) => applyBridgeMessage(state, message, 0), from);
const SUGGESTED = event({ kind: 'suggestion', text: 'run the tests' });
const ENDED = event({ kind: 'turn_end', turn: 't', reason: 'answer', detail: '' });

describe('suggested next prompt', () => {
  it('is offered once a turn has ended, the latest one in place of the one before', () => {
    const offered = play([event({ kind: 'turn_start', turn: 't' }), ENDED, SUGGESTED]);
    expect(offered.suggestion).toBe('run the tests');
    expect(play([event({ kind: 'suggestion', text: 'commit it' })], offered).suggestion).toBe(
      'commit it',
    );
  });

  it('goes as the next turn starts, a prompt arrives or the conversation is cleared', () => {
    const offered = play([SUGGESTED]);
    expect(play([event({ kind: 'turn_start', turn: 'u' })], offered).suggestion).toBeNull();
    expect(
      play([event({ kind: 'user', text: 'hi', origin: 'composer', images: 0 })], offered)
        .suggestion,
    ).toBeNull();
    expect(
      play([event({ kind: 'command_output', name: 'clear', args: '', text: '' })], offered)
        .suggestion,
    ).toBeNull();
    // Another command leaves it where it is, as the terminal's box does.
    expect(
      play([event({ kind: 'command_output', name: 'cost', args: '', text: '$0.12' })], offered)
        .suggestion,
    ).toBe('run the tests');
  });

  it('is not taken while a turn runs or a prompt is on its way to the CLI', () => {
    const running = play([event({ kind: 'turn_start', turn: 't' })]);
    expect(play([SUGGESTED], running).suggestion).toBeNull();
    expect(play([SUGGESTED], { ...INITIAL_CHAT, awaitingTurn: true }).suggestion).toBeNull();
  });
});
