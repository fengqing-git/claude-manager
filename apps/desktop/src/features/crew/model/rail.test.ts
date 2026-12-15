import { describe, expect, it } from 'vitest';
import { sampleTasks } from '@/ipc/mock/crew/samples';
import type { CrewMember, CrewTask } from '@/ipc/types';
import { groupOf, isTrouble, type Rail, type RailGroup, railByMember, railOf } from './rail';

const NOW = Date.parse('2026-12-01T12:00:00Z');
const everything = { goal: null, member: null };

const open = () => sampleTasks(NOW).filter((task) => task.state !== 'closed');

function of(rail: Rail, key: string): RailGroup | undefined {
  return rail.groups.find((group) => group.key === key);
}

function waiting(id: string, patch: Partial<CrewTask> = {}): CrewTask {
  const base = sampleTasks(NOW).find((task) => task.state === 'waiting');
  if (!base) throw new Error('no sample waits');
  return { ...base, id, next: 'itself', ...patch };
}

function card(id: string, name: string): CrewMember {
  return {
    id,
    name,
    avatar: { kind: 'icon', icon: 'code', color: 'blue' },
    worker: { agent: 'a1' },
    workerName: 'Codex',
    seats: 2,
  };
}

describe('the rail by status', () => {
  it('sets apart what needs the person and folds the rest, leaving closed tasks out', () => {
    const rail = railOf(sampleTasks(NOW), everything);
    expect(rail.you.map((task) => task.next)).toEqual(['you']);
    expect(rail.groups.map((group) => group.key)).toEqual([
      'status:working',
      'status:verify',
      'status:stopped',
      'status:waiting',
    ]);
    const held = rail.groups.reduce((sum, group) => sum + group.tasks.length, 0);
    expect(rail.you.length + held).toBe(open().length);
  });

  it('groups a task by how it stands, unless it waits for the person', () => {
    const task = waiting('t1', { state: 'asking', next: 'lead' });
    expect(groupOf(task)).toBe('asking');
    expect(groupOf({ ...task, state: 'stopped' })).toBe('stopped');
    expect(groupOf({ ...task, state: 'done' })).toBe('verify');
    expect(groupOf({ ...task, state: 'working' })).toBe('working');
    expect(groupOf({ ...task, state: 'waiting' })).toBe('waiting');
    expect(groupOf({ ...task, next: 'you' })).toBe('you');
    expect(groupOf({ ...task, state: 'closed', next: 'nobody' })).toBeNull();
  });

  it('calls a stop trouble only when nobody chose it', () => {
    const stopped = (reason: 'refused' | 'by_you' | 'by_lead' | 'by_plugin' | 'update') =>
      waiting('t1', { state: 'stopped', stop: { reason } });
    expect(isTrouble(stopped('refused'))).toBe(true);
    expect(isTrouble(stopped('by_you'))).toBe(false);
    expect(isTrouble(stopped('by_lead'))).toBe(false);
    expect(isTrouble(stopped('by_plugin'))).toBe(false);
    expect(isTrouble(stopped('update'))).toBe(false);
    expect(isTrouble(waiting('t1'))).toBe(false);
  });

  it('puts the longest waiting answer first', () => {
    const asks = (id: string, since: string) =>
      waiting(id, { state: 'asking', next: 'you', since });
    const rail = railOf(
      [asks('late', '2026-12-01T11:00:00Z'), asks('early', '2026-12-01T09:00:00Z')],
      everything,
    );
    expect(rail.you.map((task) => task.id)).toEqual(['early', 'late']);
  });

  it('folds three tasks of one worker that rest together, not two', () => {
    const rest = (id: string) =>
      waiting(id, { wait: { reason: 'resting', until: '2026-12-01T14:00:00Z' } });
    const two = railOf([rest('t1'), rest('t2')], everything);
    expect(of(two, 'status:waiting')?.rows.map((row) => row.kind)).toEqual(['task', 'task']);
    const three = of(railOf([rest('t1'), rest('t2'), rest('t3')], everything), 'status:waiting');
    expect(three?.rows).toMatchObject([
      { kind: 'fold', reason: 'resting', until: '2026-12-01T14:00:00Z' },
    ]);
    expect(three?.tasks).toHaveLength(3);
  });

  it('folds what is short of the same thing together', () => {
    const short = (id: string, of: 'computer' | 'linux' | 'files', worker: CrewTask['worker']) =>
      waiting(id, { worker, wait: { reason: 'memory', short: of } });
    const [one, other] = [{ agent: 'a1' }, { agent: 'a2' }];
    const rows = (tasks: CrewTask[]) =>
      of(railOf(tasks, everything), 'status:waiting')?.rows.map((row) => row.kind);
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
    expect(of(railOf(tasks, everything), 'status:waiting')?.rows).toHaveLength(3);
  });

  it('keeps to one goal or one member', () => {
    const tasks = sampleTasks(NOW);
    expect(railOf(tasks, { goal: 'onone', member: null })).toEqual({ you: [], groups: [] });
    const mine = railOf(tasks, { goal: null, member: 'm3back' });
    const held = [...mine.you, ...mine.groups.flatMap((group) => group.tasks)];
    expect(held.length).toBeGreaterThan(0);
    expect(held.every((task) => task.member === 'm3back')).toBe(true);
  });
});

describe('the rail by member', () => {
  it('follows the cards’ order, then the members gone since', () => {
    const cards = [card('m1', '前端'), card('m2', '後端')];
    const tasks = [
      waiting('t1', { member: 'm2', memberName: '後端' }),
      waiting('t2', { member: 'mgone', memberName: '舊成員' }),
      waiting('t3', { member: 'm1', memberName: '前端', state: 'working' }),
    ];
    const rail = railByMember(tasks, cards, everything);
    expect(rail.groups.map((group) => group.key)).toEqual([
      'member:m1',
      'member:m2',
      'member:~舊成員',
    ]);
    expect(rail.groups.map((group) => (group.by === 'member' ? group.name : null))).toEqual([
      '前端',
      '後端',
      '舊成員',
    ]);
    const gone = rail.groups[2];
    expect(gone?.by === 'member' && gone.member).toBeFalsy();
  });

  it('lists a member’s tasks by status and keeps what needs the person apart', () => {
    const cards = [card('m1', '前端')];
    const mine = (id: string, patch: Partial<CrewTask>) =>
      waiting(id, { member: 'm1', memberName: '前端', ...patch });
    const rail = railByMember(
      [
        mine('wait', {}),
        mine('done', { state: 'done' }),
        mine('work', { state: 'working' }),
        mine('you', { state: 'done', next: 'you' }),
      ],
      cards,
      everything,
    );
    expect(rail.you.map((task) => task.id)).toEqual(['you']);
    expect(rail.groups[0]?.tasks.map((task) => task.id)).toEqual(['work', 'done', 'wait']);
  });

  it('shares a row among a member’s tasks that wait for one thing', () => {
    const rest = (id: string) => waiting(id, { member: 'm1', wait: { reason: 'paused' } });
    const rail = railByMember(
      [rest('t1'), rest('t2'), rest('t3')],
      [card('m1', '前端')],
      everything,
    );
    expect(rail.groups[0]?.rows).toMatchObject([{ kind: 'fold', reason: 'paused' }]);
    expect(rail.groups[0]?.rows[0]?.key).toBe('fold:member:m1:paused');
  });
});

describe('waiting rows and versions of one spec', () => {
  it('orders waiting tasks as the scheduler will start them', () => {
    const seat = (id: string, order: number) =>
      waiting(id, { wait: { reason: 'seat', order }, member: id });
    const rail = railOf([seat('t3', 3), seat('t1', 1), seat('t2', 2)], everything);
    expect(of(rail, 'status:waiting')?.tasks.map((task) => task.id)).toEqual(['t1', 't2', 't3']);
  });

  it('folds versions of one spec together, in their order', () => {
    const version = (id: string, index: number) =>
      waiting(id, { state: 'done', variant: { group: 'v1', index, of: 2 } });
    const rail = railOf([version('b', 2), version('a', 1)], everything);
    const rows = of(rail, 'status:verify')?.rows;
    expect(rows).toMatchObject([{ kind: 'variants', group: 'v1' }]);
    expect(rows?.[0]?.kind === 'variants' && rows[0].tasks.map((task) => task.id)).toEqual([
      'a',
      'b',
    ]);
  });
});
