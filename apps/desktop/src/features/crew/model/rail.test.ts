import { describe, expect, it } from 'vitest';
import { sampleTasks } from '@/ipc/mock/crew/samples';
import type { CrewTask } from '@/ipc/types';
import { groupOf, type RailGroup, railOf } from './rail';

const NOW = Date.parse('2026-12-01T12:00:00Z');
const everything = { goal: null, member: null };

function of(groups: RailGroup[], id: RailGroup['id']): RailGroup | undefined {
  return groups.find((group) => group.id === id);
}

function waiting(id: string, patch: Partial<CrewTask>): CrewTask {
  const base = sampleTasks(NOW).find((task) => task.state === 'waiting');
  if (!base) throw new Error('no sample waits');
  return { ...base, id, ...patch };
}

describe('the rail', () => {
  it('puts what needs the person first and leaves closed tasks out', () => {
    const groups = railOf(sampleTasks(NOW), everything);
    expect(groups.map((group) => group.id)).toEqual(['you', 'working', 'lead', 'waiting']);
    expect(groups.reduce((sum, group) => sum + group.count, 0)).toBe(
      sampleTasks(NOW).filter((task) => task.state !== 'closed').length,
    );
  });

  it('gives a question for 監工, a stop and a report to 監工', () => {
    const asking = { ...waiting('t1', { state: 'asking', next: 'lead' }) };
    expect(groupOf(asking)).toBe('lead');
    expect(groupOf({ ...asking, state: 'stopped' })).toBe('lead');
    expect(groupOf({ ...asking, state: 'done' })).toBe('lead');
    expect(groupOf({ ...asking, next: 'you' })).toBe('you');
    expect(groupOf({ ...asking, state: 'closed', next: 'nobody' })).toBeNull();
  });

  it('folds three tasks of one worker that rest together, not two', () => {
    const rest = (id: string) =>
      waiting(id, { wait: { reason: 'resting', until: '2026-12-01T14:00:00Z' } });
    const two = railOf([rest('t1'), rest('t2')], everything);
    expect(of(two, 'waiting')?.rows.map((row) => row.kind)).toEqual(['task', 'task']);
    const three = of(railOf([rest('t1'), rest('t2'), rest('t3')], everything), 'waiting');
    expect(three?.rows).toMatchObject([
      { kind: 'fold', reason: 'resting', until: '2026-12-01T14:00:00Z' },
    ]);
    expect(three?.count).toBe(3);
  });

  it('folds what is short of the same thing together', () => {
    const short = (id: string, of: 'computer' | 'linux' | 'files', worker: CrewTask['worker']) =>
      waiting(id, { worker, wait: { reason: 'memory', short: of } });
    const [one, other] = [{ agent: 'a1' }, { agent: 'a2' }];
    const rows = (tasks: CrewTask[]) =>
      of(railOf(tasks, everything), 'waiting')?.rows.map((row) => row.kind);
    expect(
      rows([
        short('t1', 'computer', one),
        short('t2', 'computer', other),
        short('t3', 'computer', one),
      ]),
    ).toEqual(['fold']);
    expect(
      rows([short('t1', 'linux', one), short('t2', 'linux', other), short('t3', 'linux', one)]),
    ).toEqual(['task', 'task', 'task']);
    const files = [short('t1', 'files', one), short('t2', 'files', other)];
    expect(rows([...files, short('t3', 'files', one)])).toEqual(['fold']);
    expect(rows([...files, short('t3', 'computer', one)])).toEqual(['task', 'task', 'task']);
  });

  it('never folds tasks that wait for other tasks', () => {
    const tasks = ['t1', 't2', 't3'].map((id) =>
      waiting(id, { wait: { reason: 'dependency', tasks: ['t9'] } }),
    );
    expect(of(railOf(tasks, everything), 'waiting')?.rows).toHaveLength(3);
  });

  it('keeps to one goal or one member', () => {
    const tasks = sampleTasks(NOW);
    expect(railOf(tasks, { goal: 'onone', member: null })).toEqual([]);
    const mine = railOf(tasks, { goal: null, member: 'm3back' });
    expect(mine.flatMap((group) => group.rows).length).toBeGreaterThan(0);
    for (const group of mine) {
      for (const row of group.rows) {
        if (row.kind === 'task') expect(row.task.member).toBe('m3back');
      }
    }
  });
});
