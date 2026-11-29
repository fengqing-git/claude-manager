import { describe, expect, it } from 'vitest';
import type { TeamJob } from '@/ipc/types';
import { leaderMap } from '../mapModel';
import { jobsInGoals, LEADER, manyJobs, mapJob } from '../mapTestJobs';
import { fitView, MIN_ZOOM } from '../motion/camera';
import { overlaps, shift } from './geometry';
import { goalShape, RUNNING_RING } from './goalShape';
import { mindLayout, PILL_WIDTH, RECEDED_SCALE } from './mindLayout';
import { CENTRE_BOX, overviewLayout } from './orbitLayout';
import { nodeKey, sceneOf } from './scene';

const mapOf = (jobs: readonly TeamJob[]) => leaderMap(LEADER, jobs);

/** Everything a layout says, as plain data to compare. */
function snapshot(jobs: readonly TeamJob[]) {
  const overview = overviewLayout(mapOf(jobs).goals);
  return JSON.stringify({
    goals: overview.goals.map(({ key, x, y, shape }) => ({ key, x, y, shape })),
    tasks: [...overview.tasks],
  });
}

const reach = (radius: number) => radius + RUNNING_RING;

describe('the constellation layout', () => {
  it('is the same for the same tasks, in any order they come', () => {
    const jobs = manyJobs(60, 6);
    expect(snapshot(jobs)).toEqual(snapshot(jobs));
    expect(snapshot([...jobs].reverse())).toEqual(snapshot(jobs));
  });

  it('lets nothing overlap with 200 tasks', () => {
    const map = mapOf(manyJobs(200, 12));
    const overview = overviewLayout(map.goals);
    expect(overview.tasks.size).toBe(200);
    const boxes = overview.goals.map((goal) => shift(goal.shape.box, goal.x, goal.y));
    // Goals, with their titles and running labels, clear each other and the centre.
    boxes.forEach((box, index) => {
      expect(overlaps(box, CENTRE_BOX), `goal ${index} and the centre`).toBe(false);
      for (const other of boxes.slice(index + 1)) expect(overlaps(box, other)).toBe(false);
    });
    // No two marks drawn touch (counters included), and none sits on a planet.
    const tasks = [
      ...[...overview.tasks.values()].filter((task) => !task.hidden),
      ...overview.counters.map((counter) => ({ ...counter, id: `+${counter.goal}`, radius: 8 })),
    ];
    expect(tasks.length).toBeLessThan(200);
    tasks.forEach((task, index) => {
      for (const other of tasks.slice(index + 1)) {
        const distance = Math.hypot(task.x - other.x, task.y - other.y);
        expect(distance, `${task.id} and ${other.id}`).toBeGreaterThanOrEqual(
          task.radius + other.radius + 1,
        );
      }
      for (const goal of overview.goals) {
        const distance = Math.hypot(task.x - goal.x, task.y - goal.y);
        expect(distance).toBeGreaterThan(goal.shape.radius + reach(task.radius));
      }
    });
  });

  it('keeps every other task in its slot when one changes state or one is added', () => {
    const jobs = manyJobs(40, 3);
    const before = overviewLayout(mapOf(jobs).goals);
    const changed = jobs.map((job) =>
      job.id === 'j000' ? { ...job, state: 'done' as const } : job,
    );
    const after = overviewLayout(mapOf(changed).goals, before.slots);
    for (const [id, slot] of before.slots) {
      if (id !== 'j000') expect(after.slots.get(id), id).toBe(slot);
    }
    expect(after.slots.get('j000')).not.toBe(before.slots.get('j000'));

    const added = overviewLayout(
      mapOf([...jobs, mapJob('new', { number: 99, state: 'working' })]).goals,
      before.slots,
    );
    for (const [id, slot] of before.slots) expect(added.slots.get(id), id).toBe(slot);
  });

  it('draws what matters: running tasks on the sides, a few waiting, none of the ended', () => {
    const goal = mapOf(
      [
        mapJob('w1', { number: 1, state: 'working' }),
        mapJob('w2', { number: 2, state: 'working' }),
        mapJob('r1', { number: 3, state: 'review', conversation: 'c' }),
        ...['q1', 'q2', 'q3', 'q4', 'q5', 'q6'].map((id, index) =>
          mapJob(id, { number: 4 + index, state: 'queued' }),
        ),
        mapJob('d1', { number: 20, state: 'done' }),
        mapJob('c1', { number: 21, state: 'cancelled' }),
      ].map((job) => ({ ...job, conversation: 'c' })),
    ).goals[0];
    if (!goal) throw new Error('no goal');
    const shape = goalShape(goal);
    const spot = (id: string) => shape.spots.find((candidate) => candidate.id === id);
    expect(spot('w1')?.label).not.toBeNull();
    expect(spot('w2')?.label).not.toBeNull();
    expect(spot('r1')?.hidden).toBe(false);
    expect(['q1', 'q2', 'q3', 'q4'].map((id) => spot(id)?.hidden)).toEqual([
      false,
      false,
      false,
      false,
    ]);
    // Past four, waiting tasks are counted, and wait at the counter.
    expect(shape.more?.count).toBe(2);
    expect(spot('q5')).toMatchObject({ hidden: true, x: shape.more?.x, y: shape.more?.y });
    // The progress ring tells of the ended ones; they wait in the planet.
    expect(spot('d1')).toMatchObject({ hidden: true, x: 0, y: 0 });
    expect(spot('c1')?.hidden).toBe(true);
    // The title sits under everything that hangs below the planet.
    for (const each of shape.spots.filter((candidate) => !candidate.hidden)) {
      if (Math.abs(each.x) < 60) expect(shape.titleTop).toBeGreaterThan(each.y + each.radius);
    }
  });

  it('keeps every goal where it was when a task changes within its band', () => {
    const jobs = [
      ...manyJobs(60, 6).map((job) =>
        job.state === 'waiting_answer' ? { ...job, state: 'queued' as const } : job,
      ),
      mapJob('rv', { number: 300, state: 'review', conversation: 'c-review' }),
    ];
    const before = overviewLayout(mapOf(jobs).goals);
    const changed = jobs.map((job) =>
      job.id === 'rv' ? { ...job, state: 'changes_requested' as const } : job,
    );
    const after = overviewLayout(mapOf(changed).goals, before.slots);
    expect(after.goals.map(({ key, x, y }) => ({ key, x, y }))).toEqual(
      before.goals.map(({ key, x, y }) => ({ key, x, y })),
    );
  });

  it('fits many goals whole and still large enough to see, in the window shape', () => {
    const insets = { top: 60, right: 28, bottom: 60, left: 28 };
    const viewport = { width: 992, height: 694 };
    const aspect = viewport.width / viewport.height;
    const forty = overviewLayout(mapOf(jobsInGoals(40, 5)).goals, undefined, aspect);
    expect(fitView(forty.box, viewport, insets).scale).toBeGreaterThan(0.3);
    const eighty = overviewLayout(mapOf(jobsInGoals(80, 4)).goals, undefined, aspect);
    const view = fitView(eighty.box, viewport, insets);
    expect(view.scale).toBeGreaterThan(MIN_ZOOM);
    // Whole: every edge of the map lies within the room the controls leave.
    expect(view.x + eighty.box.left * view.scale).toBeGreaterThanOrEqual(insets.left - 0.5);
    expect(view.x + eighty.box.right * view.scale).toBeLessThanOrEqual(
      viewport.width - insets.right + 0.5,
    );
    expect(view.y + eighty.box.top * view.scale).toBeGreaterThanOrEqual(insets.top - 0.5);
    expect(view.y + eighty.box.bottom * view.scale).toBeLessThanOrEqual(
      viewport.height - insets.bottom + 0.5,
    );
    // A wider window gets a wider map.
    const wide = overviewLayout(mapOf(jobsInGoals(40, 5)).goals, undefined, 2.2).box;
    const tall = overviewLayout(mapOf(jobsInGoals(40, 5)).goals, undefined, 1).box;
    expect((wide.right - wide.left) / (wide.bottom - wide.top)).toBeGreaterThan(
      (tall.right - tall.left) / (tall.bottom - tall.top),
    );
  });

  it('places a single goal beside the centre', () => {
    const overview = overviewLayout(mapOf([mapJob('only', { state: 'working' })]).goals);
    const [goal] = overview.goals;
    expect(Math.abs(goal?.y ?? 99)).toBeLessThan(12);
    expect(goal?.x).toBeGreaterThan(CENTRE_BOX.right);
  });
});

describe('an opened goal', () => {
  const jobs = [
    ...manyJobs(48, 4),
    mapJob('late', { number: 120, state: 'working', conversation: undefined }),
  ];
  const map = mapOf(jobs);
  const overview = overviewLayout(map.goals);
  const goal = map.goals.find((each) => each.key === 'other');
  if (!goal) throw new Error('no fallback goal');

  it('lists its tasks as pills to its right, running first, the ended ones folded', () => {
    const mind = mindLayout(overview, goal, false);
    const pills = [...mind.pills.values()];
    const families = pills.map((pill) => goal.tasks.find((task) => task.id === pill.id)?.family);
    expect(families[0]).toBe('running');
    expect(families).not.toContain('done');
    expect(mind.folded.length).toBe(goal.counts.done + goal.counts.cancelled);
    expect(mind.fold?.ids).toEqual(mind.folded);
    pills.forEach((pill, index) => {
      expect(pill.x).toBeGreaterThan(mind.at.x);
      const next = pills[index + 1];
      if (next) expect(next.y).toBeGreaterThanOrEqual(pill.y + pill.height);
    });
    const open = mindLayout(overview, goal, true);
    expect(open.folded).toEqual([]);
    expect(open.pills.size).toBe(goal.tasks.length);
  });

  it('pushes the centre and the other goals clear of it', () => {
    const mind = mindLayout(overview, goal, false);
    for (const placement of overview.goals) {
      if (placement.key === goal.key) continue;
      const at = mind.receded.get(placement.key);
      if (!at) throw new Error(`no place for ${placement.key}`);
      const own = placement.shape.box;
      const box = shift(
        {
          left: own.left * RECEDED_SCALE,
          top: own.top * RECEDED_SCALE,
          right: own.right * RECEDED_SCALE,
          bottom: own.bottom * RECEDED_SCALE,
        },
        at.x,
        at.y,
      );
      expect(overlaps(box, mind.box)).toBe(false);
    }
    expect(mind.box.right).toBeGreaterThanOrEqual(mind.at.x + PILL_WIDTH);
  });

  it('turns every task of the goal into a pill in the scene, and folds the rest away', () => {
    const scene = sceneOf(overview, map, goal.key, false);
    const pose = (id: string) => scene.poses.get(nodeKey.task(id));
    const running = goal.tasks.find((task) => task.family === 'running');
    const ended = goal.tasks.find((task) => task.isEnded);
    expect(pose(running?.id ?? '')?.morph).toBe(1);
    expect(pose(running?.id ?? '')?.opacity).toBe(1);
    expect(pose(ended?.id ?? '')?.opacity).toBe(0);
    const elsewhere = map.goals.find((each) => each.key !== goal.key)?.tasks[0];
    expect(pose(elsewhere?.id ?? '')?.opacity).toBeLessThan(0.5);
    expect(scene.box).toEqual(mindLayout(overview, goal, false).box);
  });
});
