import { describe, expect, it } from 'vitest';
import type { Row } from '@/features/claudeChat/transcript/rows';
import { isLeadEventRow, isSayHeadRow, leadEvents, withLeadEvents, withSayHeads } from './leadRows';

const at = (minute: number) => new Date(Date.UTC(2026, 10, 27, 14, minute)).toISOString();
const row = (id: string): Row => ({ kind: 'assistant', id, text: id });

describe('the lines set into a main conversation', () => {
  const personal = { worker: { account: 'p' }, name: 'Personal' };
  const work = { worker: { account: 'w' }, name: 'Work' };
  const events = leadEvents(
    [{ from: work, to: personal, cause: 'five_hour_limit', at: at(20) }],
    [
      {
        seq: 4,
        at: at(10),
        job: 'tcd01',
        role: 'coding',
        worker: personal,
        what: { kind: 'handedOver', from: work, cause: 'weekly_limit', contextKept: true },
      },
      {
        seq: 5,
        at: at(11),
        job: 'other',
        what: { kind: 'handedOver', from: work, contextKept: false },
      },
    ],
    new Set(['tcd01']),
  );

  it('are each lead change and each of the goal’s handovers, in time', () => {
    expect(events.map((event) => event.kind)).toEqual(['handover', 'lead']);
  });

  it('take in, given the goal, its stopped merges, final checks and landing, not plain merges', () => {
    const flow = leadEvents(
      [],
      [
        { seq: 1, at: at(1), job: 'tcd01', goal: 'o1goal', what: { kind: 'merged', branch: 'b' } },
        {
          seq: 2,
          at: at(2),
          job: 'tcd01',
          goal: 'o1goal',
          what: { kind: 'mergeStopped', cause: 'conflict', files: 2 },
        },
        {
          seq: 3,
          at: at(3),
          job: 'other',
          what: { kind: 'mergeStopped', cause: 'conflict', files: 1 },
        },
        { seq: 4, at: at(4), goal: 'o1goal', what: { kind: 'finalChecked', passed: false } },
        { seq: 5, at: at(5), goal: 'o2goal', what: { kind: 'finalChecked', passed: true } },
        { seq: 6, at: at(6), goal: 'o1goal', what: { kind: 'landed', into: 'main' } },
      ],
      new Set(['tcd01']),
      [],
      'o1goal',
    );
    expect(flow.map((event) => event.id)).toEqual(['flow-2', 'flow-4', 'flow-6']);
    // Without the goal, the lines are what they were before phase 2.
    expect(
      leadEvents(
        [],
        [{ seq: 1, at: at(1), goal: 'o1goal', what: { kind: 'landed', into: 'main' } }],
        new Set(),
      ),
    ).toEqual([]);
  });

  it('stand among the rows where they happened', () => {
    const times: Record<string, number> = {
      a: Date.parse(at(5)),
      b: Date.parse(at(15)),
      c: Date.parse(at(30)),
    };
    const placed = withLeadEvents(
      [row('a'), row('b'), row('c')],
      events,
      (id) => times[id] ?? null,
    );
    expect(placed.map((one) => (isLeadEventRow(one) ? one.event.kind : one.id))).toEqual([
      'a',
      'handover',
      'b',
      'lead',
      'c',
    ]);
  });

  it('come last when nothing came after them', () => {
    const placed = withLeadEvents([row('a')], events, () => Date.parse(at(1)));
    expect(placed.map((one) => (isLeadEventRow(one) ? one.event.kind : one.id))).toEqual([
      'a',
      'handover',
      'lead',
    ]);
  });
});

describe('監工’s heads in its conversation', () => {
  const user = (id: string): Row => ({ kind: 'user', id, text: id, images: [] });
  const summary = (id: string): Row => ({
    kind: 'turn_summary',
    id,
    files: 0,
    durationMs: 1000,
    tokens: null,
    costUsd: null,
  });
  const shape = (rows: readonly Row[]) =>
    rows.map((one) =>
      isSayHeadRow(one)
        ? `head:${one.say.item}:${one.say.namesWho ? 'who' : 'when'}`
        : isLeadEventRow(one)
          ? one.event.kind
          : one.id,
    );

  it('heads each turn’s first answer, naming who answers first and after 監工 changed', () => {
    const personal = { worker: { account: 'p' }, name: 'Personal' };
    const work = { worker: { account: 'w' }, name: 'Work' };
    const [lead] = leadEvents([{ from: work, to: personal, at: at(20) }], [], new Set());
    const rows: Row[] = [
      user('u1'),
      row('a1'),
      row('a2'),
      summary('s1'),
      user('u2'),
      row('a3'),
      summary('s2'),
      { kind: 'own', id: 'lead-change', event: lead } as Row,
      user('u3'),
      row('a4'),
    ];
    expect(shape(withSayHeads(rows))).toEqual([
      'u1',
      'head:a1:who',
      'a1',
      'a2',
      's1',
      'u2',
      'head:a3:when',
      'a3',
      's2',
      'lead',
      'u3',
      'head:a4:who',
      'a4',
    ]);
  });

  it('heads none of what is not 監工’s own', () => {
    expect(shape(withSayHeads([user('u1'), summary('s1')]))).toEqual(['u1', 's1']);
  });
});
