import { describe, expect, it } from 'vitest';
import { finished } from '../testing/notices';
import { dueOf, LINGER_MS, Stays, UNDO_MS } from './clocks';
import type { Card } from './desk';
import { blankEntry, type Phase } from './entry';

const stays = (...ids: string[]) => new Map(ids.map((id) => [id, 8000]));

describe('how long a card that asks for nothing stays', () => {
  it('is eight seconds in sight', () => {
    const clock = new Stays();
    clock.update(stays('a'), true, 1000);
    expect(clock.next()).toBe(8000);
    expect(clock.over(8999)).toEqual([]);
    expect(clock.over(9000)).toEqual(['a']);
  });

  it('counts each card from when it came', () => {
    const clock = new Stays();
    clock.update(stays('a'), true, 0);
    clock.update(stays('a', 'b'), true, 5000);
    expect(clock.next()).toBe(3000);
    expect(clock.over(8000)).toEqual(['a']);
    clock.update(stays('b'), true, 8000);
    expect(clock.next()).toBe(5000);
  });

  it('stands still while somebody is at the cards', () => {
    const clock = new Stays();
    clock.update(stays('a'), true, 0);
    clock.update(stays('a'), false, 2000);
    expect(clock.next()).toBeNull();
    expect(clock.over(60_000)).toEqual([]);
    clock.update(stays('a'), true, 60_000);
    expect(clock.next()).toBe(6000);
  });

  it('leaves a moment to look away', () => {
    const clock = new Stays();
    clock.update(stays('a'), true, 0);
    clock.update(stays('a'), false, 7900);
    clock.update(stays('a'), true, 20_000);
    expect(clock.next()).toBe(LINGER_MS);
  });

  it('starts anew for a card that asked for the person in between', () => {
    const clock = new Stays();
    clock.update(stays('a'), true, 0);
    clock.update(stays(), true, 7000);
    clock.update(stays('a'), true, 9000);
    expect(clock.next()).toBe(8000);
  });
});

describe('what a card does by itself', () => {
  const notice = finished('f');
  const card = (phase: Phase, change: Partial<Card> = {}): Card => ({
    id: 'f',
    notice,
    entry: { ...blankEntry(notice), phase },
    why: null,
    ...change,
  });

  it('sends an answer three seconds after it was given', () => {
    const reply = { kind: 'gotIt' } as const;
    expect(UNDO_MS).toBe(3000);
    expect(dueOf(card({ kind: 'counting', reply, round: 0 }))).toEqual({
      after: 3000,
      what: 'send',
    });
  });

  it('waits for the person with everything else that is theirs', () => {
    expect(dueOf(card({ kind: 'open' }))).toBeNull();
    expect(dueOf(card({ kind: 'wordless' }))).toBeNull();
    expect(dueOf(card({ kind: 'parting' }))).toBeNull();
    const reply = { kind: 'gotIt' } as const;
    expect(dueOf(card({ kind: 'failed', problem: 'offline', reply, key: 'k' }))).toBeNull();
  });

  it('leaves once it is over, but never with words in it', () => {
    const over = card({ kind: 'open' }, { why: 'answered' });
    expect(dueOf(over)?.what).toBe('drop');
    const pages = [{ picked: [], typed: 'but first' }];
    expect(dueOf({ ...over, entry: { ...over.entry, pages } })).toBeNull();
  });
});
