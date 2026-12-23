import { describe, expect, it } from 'vitest';
import type { ChatItem } from '../chatModel';
import { arrivalsAfter } from './arrivals';
import { groupRows } from './rows';

const said = (id: string): ChatItem => ({ kind: 'assistant', id, text: 'Done.' });
const thought = (id: string): ChatItem => ({
  kind: 'thinking',
  id,
  text: 'Hm.',
  startedAt: 0,
  endedAt: 1,
});
const ran = (id: string): ChatItem => ({
  kind: 'tool',
  id,
  tool: 'Bash',
  input: { command: 'ls' },
  state: 'done',
  output: '',
});
const card = (id: string): ChatItem => ({
  kind: 'request',
  id,
  request: 'plan',
  tool: 'ExitPlanMode',
  input: { plan: 'Step one' },
  canRemember: false,
  state: 'denied',
  summary: '',
  suggestions: [],
});
const count = (seen: string | null, ...items: ChatItem[]) =>
  arrivalsAfter(groupRows(items), seen, new Set(['own']));

describe('what came in below', () => {
  it('counts what Claude said, not its tools, its thoughts or the person’s own words', () => {
    const own: ChatItem = { kind: 'user', id: 'own', text: 'Go on.', images: [] };
    expect(count('a', said('a'), ran('b'), thought('c'), own, said('d'), ran('e'), said('f'))).toBe(
      2,
    );
    expect(count('f', said('a'), said('f'))).toBe(0);
  });

  it('counts a card, unless the person answered it themselves', () => {
    expect(count('a', said('a'), card('b'), card('own'), said('c'))).toBe(2);
  });

  it('counts on from a thought seen on its own that has joined the calls after it', () => {
    expect(count('b', said('a'), thought('b'))).toBe(0);
    expect(count('b', said('a'), thought('b'), ran('c'), said('d'))).toBe(1);
  });

  it('says nothing once it is not known what was seen last', () => {
    expect(count(null, said('a'))).toBe(0);
    expect(count('cleared', said('a'), said('b'))).toBe(0);
  });
});
