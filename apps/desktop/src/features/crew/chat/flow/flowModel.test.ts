import { describe, expect, it } from 'vitest';
import type { CrewFlow, CrewTask } from '@/ipc/types';
import type { TrayEntry } from '../../model/inbox';
import {
  BRANCH_STALE_MS,
  decisionsOf,
  goalOfEntry,
  inlineOptions,
  isStale,
  MAX_DECISIONS,
  stuckStage,
  waitingSince,
} from './flowModel';

const NOW = Date.parse('2026-03-02T12:00:00Z');
const ago = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();

const flow = (patch: Partial<CrewFlow> = {}): CrewFlow => ({
  goal: 'o1goal',
  landedToday: 0,
  landedYesterday: 0,
  queue: 0,
  stages: [],
  ...patch,
});

const task = (id: string, goal: string) => ({ id, goal, title: id }) as CrewTask;

const ask = (id: string, goal: string | undefined, minutes: number): TrayEntry => ({
  kind: 'item',
  key: `ask:${id}`,
  at: ago(minutes),
  item: { key: `ask:${id}`, kind: 'ask', id, at: ago(minutes), ...(goal ? { goal } : {}) },
  task: undefined,
});

describe('the flow card’s model', () => {
  it('fades a reading of the work branch once it is over an hour old', () => {
    expect(isStale({ state: 'green', at: ago(59) }, NOW)).toBe(false);
    expect(
      isStale({ state: 'red', at: new Date(NOW - BRANCH_STALE_MS - 1).toISOString() }, NOW),
    ).toBe(true);
  });

  it('says since when done work waits, and nothing while none does', () => {
    expect(waitingSince(flow({ queue: 2, queueSince: ago(90) }))).toBe(ago(90));
    expect(waitingSince(flow({ queue: 0, queueSince: ago(90) }))).toBeNull();
    expect(waitingSince(flow({ queue: 2 }))).toBeNull();
    expect(waitingSince(flow({ queue: 2, queueSince: 'not a time' }))).toBeNull();
  });

  it('takes the stage the daemon lists first as the most stuck', () => {
    const stages = [
      { step: 'lead', count: 2, oldest: ago(180) },
      { step: 'start', count: 5, oldest: ago(10) },
    ] as const;
    expect(stuckStage(flow({ stages: [...stages] }))?.step).toBe('lead');
    expect(stuckStage(flow())).toBeUndefined();
  });

  it('finds the goal an entry is about, through its task when the item names none', () => {
    expect(goalOfEntry(ask('k1', 'o1goal', 3))).toBe('o1goal');
    expect(
      goalOfEntry({ kind: 'task', key: 'task:t1', at: ago(1), task: task('t1', 'o2goal') }),
    ).toBe('o2goal');
    const ofTask: TrayEntry = {
      kind: 'item',
      key: 'folder:t2',
      at: ago(2),
      item: { key: 'folder:t2', kind: 'folder', task: 't2', at: ago(2) },
      task: task('t2', 'o3goal'),
    };
    expect(goalOfEntry(ofTask)).toBe('o3goal');
    const signIn: TrayEntry = {
      kind: 'item',
      key: 'sign_in:a1',
      at: ago(4),
      item: { key: 'sign_in:a1', kind: 'sign_in', at: ago(4) },
      task: undefined,
    };
    expect(goalOfEntry(signIn)).toBeUndefined();
  });

  it('keeps the first three of the goal’s entries, in order, and counts the rest', () => {
    const entries = [
      ask('k1', 'o1goal', 50),
      ask('k2', 'o2goal', 40),
      ask('k3', 'o1goal', 30),
      ask('k4', undefined, 25),
      ask('k5', 'o1goal', 20),
      ask('k6', 'o1goal', 10),
      ask('k7', 'o1goal', 5),
    ];
    const { shown, more } = decisionsOf(entries, 'o1goal');
    expect(shown.map((entry) => entry.key)).toEqual(['ask:k1', 'ask:k3', 'ask:k5']);
    expect(shown).toHaveLength(MAX_DECISIONS);
    expect(more).toBe(2);
    expect(decisionsOf(entries.slice(0, 3), 'o1goal')).toEqual({
      shown: [entries[0], entries[2]],
      more: 0,
    });
    expect(decisionsOf([], 'o1goal')).toEqual({ shown: [], more: 0 });
  });

  it('offers answers as buttons only when there are one or two short ones', () => {
    expect(inlineOptions(['附上', '不附'])).toEqual(['附上', '不附']);
    expect(inlineOptions(['Yes'])).toEqual(['Yes']);
    expect(inlineOptions(['寄信', '簡訊', '兩種都做'])).toBeNull();
    expect(inlineOptions(['Ship it now', 'Wait for the review to finish first'])).toBeNull();
    expect(inlineOptions([])).toBeNull();
    expect(inlineOptions(undefined)).toBeNull();
  });
});
