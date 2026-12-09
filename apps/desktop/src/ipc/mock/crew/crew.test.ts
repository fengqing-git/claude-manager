import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { DaemonEvent } from '@/ipc/types';
import { crewIds } from '.';

function connect() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const events: DaemonEvent[] = [];
  connection.client.subscribe((event) => events.push(event));
  return { client: connection.client, events };
}

const openTasks = async (client: ReturnType<typeof connect>['client']) =>
  (await client.call('crew.tasks', { project: crewIds.app })).tasks;

describe('tasks', () => {
  it('lists the open ones and pages through the closed ones by search', async () => {
    const { client } = connect();
    const open = await openTasks(client);
    expect(open.every((task) => task.state !== 'closed')).toBe(true);
    const first = await client.call('crew.tasks', {
      project: crewIds.app,
      closed: true,
      limit: 20,
    });
    expect(first.tasks).toHaveLength(20);
    const rest = await client.call('crew.tasks', {
      project: crewIds.app,
      closed: true,
      limit: 20,
      after: first.next ?? '',
    });
    expect(rest.tasks).toHaveLength(first.total - 20);
    expect(rest.next).toBeUndefined();
    const found = await client.call('crew.tasks', {
      project: crewIds.app,
      closed: true,
      text: '第 7 項',
    });
    expect(found.tasks.map((task) => task.title)).toEqual(['登入改版：第 7 項']);
  });

  it('tells what finished work came to, lists each result and lands what was merged', async () => {
    const { client, events } = connect();
    const goal = (await client.call('crew.goals', { project: crewIds.app }))[0];
    const id = goal?.id ?? '';
    expect(goal?.counts).toMatchObject({ closed: 23, landed: 11, unlanded: 10, unmerged: 3 });
    const of = async (result: 'landed' | 'unlanded' | 'unmerged') =>
      (await client.call('crew.tasks', { goal: id, result, closed: true })).tasks;
    // Done and not accepted: open ones as well as closed.
    const unlanded = await of('unlanded');
    expect(unlanded.map((task) => task.state)).toContain('done');
    expect(unlanded.every((task) => task.result === 'unlanded')).toBe(true);
    expect((await of('unmerged')).every((task) => task.closed?.how === 'discarded')).toBe(true);
    expect(await of('landed')).toHaveLength(11);

    const landed = await client.call('crew.landGoal', { goal: id });
    expect(landed.counts).toMatchObject({ landed: 20, unlanded: 1, unmerged: 3 });
    const marked = events.flatMap((event) =>
      event.event === 'crew.task' && event.data.result === 'landed' ? [event.data] : [],
    );
    expect(marked).toHaveLength(9);
    expect(marked.every((task) => task.closed?.landedAt === landed.landing?.at)).toBe(true);
  });

  it('takes a message in any state and says what happened to it', async () => {
    const { client } = connect();
    const open = await openTasks(client);
    const by = (state: string) => open.find((task) => task.state === state)?.id ?? '';
    const send = (task: string) => client.call('crew.send', { task, text: '改一下' });
    expect((await send(by('working'))).when).toBe('next_step');
    expect((await send(by('waiting'))).when).toBe('with_start');
    const resumed = await send(by('done'));
    expect([resumed.when, resumed.task.state]).toEqual(['resumes', 'working']);
  });

  it('goes on once its question is answered, only once', async () => {
    const { client } = connect();
    const asking = (await openTasks(client)).find((task) => task.state === 'asking');
    const answer = { task: asking?.id ?? '', question: 'q1', answer: '寄信' };
    expect((await client.call('crew.answer', answer)).state).toBe('working');
    await expect(client.call('crew.answer', answer)).rejects.toMatchObject({
      apiError: { code: 'conflict' },
    });
  });

  it('says at once which files conflict and leaves the task as it was', async () => {
    const { client } = connect();
    const task = (await openTasks(client)).find((each) => each.title.includes('權杖'));
    const [merge] = await client.call('crew.mergeTasks', { tasks: [task?.id ?? ''] });
    expect(merge).toMatchObject({ result: 'conflict', task: { state: 'working' } });
  });
});

it('pauses everything and goes on with what it paused', async () => {
  const { client } = connect();
  const working = (await openTasks(client)).filter((task) => task.state === 'working').length;
  expect(await client.call('crew.pauseAll', null)).toMatchObject({ paused: true, held: working });
  await client.call('crew.resumeAll', null);
  expect((await openTasks(client)).filter((task) => task.state === 'working')).toHaveLength(
    working,
  );
});

it('stops a goal with all its tasks', async () => {
  const { client } = connect();
  const goal = (await client.call('crew.goals', { project: crewIds.app }))[0];
  const stopped = await client.call('crew.stopGoal', { goal: goal?.id ?? '' });
  expect(stopped.counts).toMatchObject({ working: 0, waiting: 0 });
});

it('keeps a name to one member and leads first', async () => {
  const { client } = connect();
  const add = (name: string, isLead: boolean) =>
    client.call('crew.addMember', {
      project: crewIds.app,
      member: { name, worker: { agent: 'a1cx' }, ...(isLead ? { isLead } : {}) },
    });
  await expect(add('後端', false)).rejects.toMatchObject({ apiError: { code: 'conflict' } });
  const project = await add('第三駕駛員', true);
  const lastLead = project.members.findLastIndex((member) => member.isLead);
  expect(project.members[lastLead]?.name).toBe('第三駕駛員');
  expect(project.members.slice(lastLead + 1).some((member) => member.isLead)).toBe(false);
});

it('tells a change of a task, its goal and who works', async () => {
  const { client, events } = connect();
  const task = (await openTasks(client)).find((each) => each.state === 'working');
  await client.call('crew.stopTask', { task: task?.id ?? '' });
  const names = events.map((event) => event.event);
  expect(names).toEqual(expect.arrayContaining(['crew.task', 'crew.goal', 'crew.workers']));
});
