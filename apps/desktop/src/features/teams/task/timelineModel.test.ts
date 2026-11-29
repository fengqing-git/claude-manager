import { describe, expect, it } from 'vitest';
import type { TeamActivity, TeamJob } from '@/ipc/types';
import { timelineOf } from './timelineModel';

const job = { id: 'j1', createdAt: '2026-11-28T09:00:00Z' } as TeamJob;
const codex = { worker: { agent: 'a7k2' }, name: 'Codex' };

function entry(seq: number, what: TeamActivity['what'], jobId = 'j1'): TeamActivity {
  return { seq, at: `2026-11-28T09:0${seq}:00Z`, job: jobId, role: 'coding', what };
}

describe('a task’s history', () => {
  it('tells when the task moved to another role and when its pin was dropped', () => {
    const events = timelineOf(
      job,
      [],
      [
        entry(1, { kind: 'rerouted', from: 'docs', step: 'role' }),
        entry(2, { kind: 'unpinned', worker: codex }),
        entry(3, { kind: 'unpinned', worker: codex }, 'j2'),
      ],
    );
    expect(
      events.map((event) => (event.kind === 'activity' ? event.entry.what.kind : event.kind)),
    ).toEqual(['dispatched', 'rerouted', 'unpinned']);
  });
});
