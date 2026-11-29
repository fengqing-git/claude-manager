import { describe, expect, it } from 'vitest';
import { type ChatState, INITIAL_CHAT } from './chatModel';
import { ownSession } from './ownSession';

function chatOf(sessionId: string | null, ids: string[]): ChatState {
  return {
    ...INITIAL_CHAT,
    sessionId,
    items: ids.map((id) => ({ kind: 'user' as const, id, text: 'hi', images: [] })),
  };
}

describe('the session a chat tab holds as its own', () => {
  it('is its session once something was said in it, and none before', () => {
    expect(ownSession(chatOf('s1', []), {})).toBeNull();
    expect(ownSession(chatOf('s1', ['user-1']), {})).toBe('s1');
    expect(ownSession(chatOf(null, ['user-1']), {})).toBeNull();
  });

  it('is none for a fork until something new is said in it', () => {
    const tab = { resume: 'original', fork: true };
    expect(ownSession(chatOf('forked', ['history-1']), tab)).toBeNull();
    expect(ownSession(chatOf('forked', ['history-1', 'user-2']), tab)).toBe('forked');
  });

  it('is never the session a fork was made from, which would write into the original', () => {
    const tab = { resume: 'original', fork: true };
    expect(ownSession(chatOf('original', ['history-1', 'user-2']), tab)).toBeNull();
    // A tab that resumed it, not forked it, writes on in it.
    expect(ownSession(chatOf('original', ['history-1']), { resume: 'original' })).toBe('original');
  });
});
