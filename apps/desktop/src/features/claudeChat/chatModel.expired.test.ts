import { describe, expect, it } from 'vitest';
import { applyBridgeMessage, type ChatState, INITIAL_CHAT, markRequest } from './chatModel';
import type { BridgeMessage, CancelReason, ChatEvent, RequestKind } from './protocol';

const QUESTIONS = {
  questions: [
    { question: 'Which database?', options: [{ label: 'Postgres' }, { label: 'SQLite' }] },
    { question: 'Which cache?', options: [{ label: 'Redis' }] },
  ],
};

const event = (value: ChatEvent): BridgeMessage => ({ type: 'event', event: value });
const request = (id: string, kind: RequestKind = 'question'): BridgeMessage => ({
  type: 'permission',
  id,
  kind,
  tool: kind === 'question' ? 'AskUserQuestion' : kind === 'plan' ? 'ExitPlanMode' : 'Bash',
  input: kind === 'question' ? QUESTIONS : kind === 'plan' ? { plan: '# Plan' } : {},
  canRemember: false,
});
const cancel = (id: string, reason: CancelReason): BridgeMessage => ({
  type: 'permission_cancel',
  id,
  reason,
});
const play = (messages: BridgeMessage[], from: ChatState = INITIAL_CHAT) =>
  messages.reduce((state, message) => applyBridgeMessage(state, message), from);

describe('a card nobody answered in time', () => {
  it('moves to the terminal, and the terminal waits on its first question', () => {
    const state = play([request('1'), cancel('1', 'expired')]);
    expect(state.items[0]).toMatchObject({ state: 'moved', isExpired: true });
    expect(state.attention).toEqual({
      reason: 'question',
      message: 'Which database?',
      isExpired: true,
    });
  });

  it.each<[RequestKind, string]>([
    ['permission', 'permission'],
    ['plan', 'plan'],
  ])('waits in the terminal for a %s, with no words of its own', (kind, reason) => {
    const state = play([request('1', kind), cancel('1', 'expired')]);
    expect(state.attention).toEqual({ reason, message: '', isExpired: true });
  });

  it('moves a sub-session’s request without making the terminal wait', () => {
    const state = play([request('1', 'session'), cancel('1', 'expired')]);
    expect(state.items[0]).toMatchObject({ state: 'moved', isExpired: true });
    expect(state.attention).toBeNull();
  });

  it.each<['allowed' | 'denied']>([['allowed'], ['denied']])(
    'moves one %s here that the bridge never took, keeping nothing of that answer',
    (answer) => {
      const asked = markRequest(play([request('1', 'plan')]), 'request-1', answer, 'Approved');
      const chosen: ChatState = {
        ...asked,
        items: asked.items.map((item) =>
          item.kind === 'request' ? { ...item, planMode: 'auto' } : item,
        ),
      };
      const state = play([cancel('1', 'expired')], chosen);
      expect(state.items[0]).toMatchObject({ state: 'moved', summary: '', isExpired: true });
      expect(state.items[0]).not.toHaveProperty('planMode');
      expect(state.attention).toMatchObject({ reason: 'plan', isExpired: true });
    },
  );

  it('leaves a card the hooks beneath already overruled, and one that ended otherwise', () => {
    const allowed = markRequest(play([request('1', 'permission')]), 'request-1', 'allowed');
    const overruled = play(
      [event({ kind: 'permission_settled', id: '1', outcome: 'ask', reason: '' })],
      allowed,
    );
    expect(play([cancel('1', 'expired')], overruled)).toBe(overruled);
    for (const reason of ['aborted', 'terminal'] as const) {
      const ended = play([request('2'), cancel('2', reason)]);
      expect(play([cancel('2', 'expired')], ended)).toBe(ended);
    }
  });

  it('moves the same way when an answer to it was refused, and only once', () => {
    const refused: BridgeMessage = { type: 'answer_refused', id: '1' };
    const answered = markRequest(play([request('1')]), 'request-1', 'allowed', 'SQLite');
    const state = play([refused], answered);
    expect(state.items[0]).toMatchObject({ state: 'moved', summary: '', isExpired: true });
    expect(play([refused], state)).toBe(state);
    expect(play([{ type: 'answer_refused', id: 'other' }], state)).toBe(state);
  });

  it('keeps what the expiry said when the plugin tells of that same dialog', () => {
    const expired = play([request('1'), cancel('1', 'expired')]);
    const told = play(
      [
        event({
          kind: 'attention',
          reason: 'question',
          message: 'Claude needs you',
          skipped: true,
        }),
      ],
      expired,
    );
    expect(told.attention).toEqual(expired.attention);
    expect(told.org.hasSkippedPrompt).toBe(true);
  });

  it.each<[string, BridgeMessage]>([
    [
      'a call ends',
      event({
        kind: 'tool_end',
        id: 'a',
        isError: false,
        text: '',
        agent: null,
        task: null,
        worktree: null,
      }),
    ],
    ['the turn ends', event({ kind: 'turn_end', turn: 't', reason: 'answer', detail: '' })],
    ['Claude writes on', event({ kind: 'text', turn: 't', block: '0.0', text: 'So' })],
    ['a request reaches the view', request('9', 'permission')],
  ])('no longer waits once %s: it was answered in the terminal', (_name, message) => {
    const expired = play([request('1'), cancel('1', 'expired')]);
    const state = play([message], expired);
    expect(state.attention).toBeNull();
    expect(state.items[0]).toMatchObject({ state: 'moved', isExpired: true });
  });
});

describe('a card withdrawn otherwise', () => {
  it('ends only a waiting card, as before: a stop cancels it, the terminal takes it', () => {
    const stopped = play([request('1'), cancel('1', 'aborted')]);
    expect(stopped.items[0]).toMatchObject({ state: 'cancelled' });
    const moved = play([request('1'), cancel('1', 'terminal')]);
    expect(moved.items[0]).toMatchObject({ state: 'moved' });
    expect(moved.items[0]).not.toHaveProperty('isExpired');
    expect(moved.attention).toBeNull();
    const answered = markRequest(play([request('1')]), 'request-1', 'allowed', 'SQLite');
    expect(play([cancel('1', 'terminal')], answered)).toEqual(answered);
    expect(play([cancel('1', 'aborted')], answered)).toEqual(answered);
  });
});
