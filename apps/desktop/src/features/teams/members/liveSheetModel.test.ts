import { describe, expect, it } from 'vitest';
import type { TeamActivity, TeamJob, TeamWorkerView } from '@/ipc/types';
import { effortLevel, handoverLines, liveStanding } from './liveSheetModel';

const view = (patch: Partial<TeamWorkerView> = {}): TeamWorkerView =>
  ({
    worker: { account: 'a1' },
    name: 'Demo1',
    kind: 'account',
    state: 'working',
    running: [],
    assignments: [],
    ...patch,
  }) as TeamWorkerView;

const job = (state: TeamJob['state']) =>
  ({
    id: 'j1',
    state,
    runStartedAt: '2026-11-27T10:00:00Z',
    updatedAt: '2026-11-27T10:05:00Z',
  }) as TeamJob;

describe('a member’s live view', () => {
  it('says paused or resting before the work it holds', () => {
    expect(liveStanding(view({ state: 'held' }), job('working'), [])).toEqual({ kind: 'held' });
    expect(
      liveStanding(
        view({ state: 'five_hour_limit', until: '2026-11-27T14:20:00Z' }),
        job('working'),
        [],
      ),
    ).toEqual({ kind: 'resting', until: '2026-11-27T14:20:00Z' });
    expect(liveStanding(view(), job('working'), [])).toEqual({
      kind: 'working',
      since: '2026-11-27T10:00:00Z',
    });
    expect(liveStanding(view({ state: 'available' }), undefined, [{} as never])).toEqual({
      kind: 'leading',
      goals: 1,
    });
    expect(liveStanding(view({ state: 'available' }), job('queued'), [])).toEqual({ kind: 'idle' });
  });

  it('lights one effort bar for low and all five for max', () => {
    expect([undefined, 'low', 'medium', 'high', 'xhigh', 'max', 'ultra'].map(effortLevel)).toEqual([
      0, 1, 2, 3, 4, 5, 5,
    ]);
  });

  it('lists the work that changed hands to or from it, newest first', () => {
    const me = { worker: { account: 'a1' }, name: 'Demo1' };
    const other = { worker: { account: 'a2' }, name: 'Lucky' };
    const entries = [
      {
        seq: 1,
        at: '2026-11-27T10:00:00Z',
        job: 'j1',
        worker: me,
        what: { kind: 'handedOver', from: other, cause: 'five_hour_limit' },
      },
      {
        seq: 2,
        at: '2026-11-27T11:00:00Z',
        job: 'j2',
        worker: other,
        what: { kind: 'handedOver', from: me },
      },
      { seq: 3, at: '2026-11-27T12:00:00Z', goal: 'g1', worker: me, what: { kind: 'leadChanged' } },
      { seq: 4, at: '2026-11-27T12:30:00Z', job: 'j3', worker: other, what: { kind: 'started' } },
    ] as unknown as TeamActivity[];
    expect(handoverLines(view(), entries).map((line) => line.kind)).toEqual([
      'ledGoal',
      'left',
      'took',
    ]);
  });
});
