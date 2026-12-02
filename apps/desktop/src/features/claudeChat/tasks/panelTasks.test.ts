import { describe, expect, it } from 'vitest';
import { panelTasks, runningCount } from './panelTasks';
import type { BackgroundTask } from './taskModel';

function task(
  id: string,
  state: BackgroundTask['state'],
  startedAt: number | null,
  patch: Partial<BackgroundTask> = {},
): BackgroundTask {
  return {
    id,
    kind: 'agent',
    title: id,
    detail: '',
    command: '',
    state,
    isBackground: true,
    startedAt,
    endedAt: state === 'running' || startedAt === null ? null : startedAt + 60_000,
    cliId: id,
    steps: [],
    summary: '',
    result: '',
    isHandedBack: false,
    isCleared: false,
    model: null,
    effort: null,
    branch: null,
    ...patch,
  };
}

describe('the background tasks panel', () => {
  it('lists those at work oldest first and the ended ones latest first', () => {
    const { running, finished } = panelTasks([
      task('late', 'running', 9),
      task('early', 'running', 2),
      task('first', 'done', 1),
      task('last', 'failed', 5),
      task('gone', 'done', 7, { isCleared: true }),
    ]);
    expect(running.map((each) => each.id)).toEqual(['early', 'late']);
    expect(finished.map((each) => each.id)).toEqual(['last', 'first']);
  });

  it('puts the later of two saved tasks first, whose times were not kept', () => {
    const { finished } = panelTasks([task('a', 'done', null), task('b', 'done', null)]);
    expect(finished.map((each) => each.id)).toEqual(['b', 'a']);
  });

  it('counts those at work', () => {
    expect(runningCount([task('a', 'running', 0), task('b', 'stopped', 0)])).toBe(1);
  });
});
