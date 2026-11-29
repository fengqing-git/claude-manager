import { describe, expect, it } from 'vitest';
import { applyBridgeMessage, type ChatState, INITIAL_CHAT, markRequest } from './chatModel';
import { MAX_ANSWER_LABEL_CHARS, parseBridgeLine } from './protocol';

const asked = (id: string): ChatState =>
  applyBridgeMessage(INITIAL_CHAT, {
    type: 'permission',
    id,
    kind: 'permission',
    tool: 'Bash',
    input: {},
    canRemember: true,
  });

const answered = (fields: Record<string, unknown>) =>
  parseBridgeLine(JSON.stringify({ type: 'answered', id: '3', decision: 'allow', ...fields }));

describe('the bridge saying it took an answer', () => {
  it('is read with its decision and the words of the answer, cut as the bridge cuts them', () => {
    expect(answered({ label: 'Allow once' })).toEqual({
      type: 'answered',
      id: '3',
      decision: 'allow',
      label: 'Allow once',
    });
    expect(answered({})).toMatchObject({ label: null });
    expect(answered({ label: 7 })).toMatchObject({ label: null });
    const long = answered({ label: 'é'.repeat(3000) });
    expect(long && 'label' in long ? long.label?.length : 0).toBe(MAX_ANSWER_LABEL_CHARS);
  });

  it('is not read without an id or with a decision the bridge never sends', () => {
    expect(answered({ id: '' })).toBeNull();
    expect(answered({ decision: 'always' })).toBeNull();
  });

  it('marks a waiting card answered, as the decision says', () => {
    const cases = [
      ['allow', 'allowed'],
      ['allow_session', 'allowed'],
      ['deny', 'denied'],
      ['terminal', 'moved'],
    ] as const;
    for (const [decision, state] of cases) {
      const next = applyBridgeMessage(asked('3'), {
        type: 'answered',
        id: '3',
        decision,
        label: 'Said so',
      });
      expect(next.items[0]).toMatchObject({ state, summary: 'Said so' });
    }
  });

  it('leaves what this view already wrote on an answered card', () => {
    const local = markRequest(asked('3'), 'request-3', 'denied', 'Not now');
    const next = applyBridgeMessage(local, {
      type: 'answered',
      id: '3',
      decision: 'allow',
      label: 'Other words',
    });
    expect(next).toBe(local);
  });

  it('changes nothing for a request with no card', () => {
    const state = asked('3');
    const next = applyBridgeMessage(state, {
      type: 'answered',
      id: '4',
      decision: 'allow',
      label: null,
    });
    expect(next).toBe(state);
  });
});
