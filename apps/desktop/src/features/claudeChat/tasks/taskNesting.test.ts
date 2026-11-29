import { describe, expect, it } from 'vitest';
import type { ToolChild } from '../chatModel';
import type { BackgroundTask } from './taskModel';
import { latestStep, nestTasks } from './taskNesting';

function task(id: string, cliId: string | null, parent?: string): BackgroundTask {
  return {
    id,
    kind: 'agent',
    title: id,
    detail: '',
    command: '',
    state: 'running',
    isBackground: true,
    startedAt: 0,
    endedAt: null,
    cliId,
    steps: [],
    summary: '',
    result: '',
    isHandedBack: false,
    isCleared: false,
    model: null,
    effort: null,
    branch: null,
    ...(parent ? { parent } : {}),
  };
}

const self = (row: BackgroundTask) => row;
const shape = (rows: ReturnType<typeof nestTasks<BackgroundTask>>) =>
  rows.map(({ row, depth, parent }) => [row.id, depth, parent?.id ?? null]);

describe('tasks a subagent started', () => {
  it('follow the subagent that started them, as deep as they go, the rest in their order', () => {
    const rows = [
      task('plan', 'a1'),
      task('other', 'a9'),
      task('read', 'a2', 'a1'),
      task('lexer', 'a3', 'a2'),
      task('build', null, 'a1'),
    ];
    expect(shape(nestTasks(rows, self))).toEqual([
      ['plan', 0, null],
      ['read', 1, 'plan'],
      ['lexer', 2, 'read'],
      ['build', 1, 'plan'],
      ['other', 0, null],
    ]);
  });

  it('stand at the top when the subagent that started them is in another list', () => {
    const rows = [task('read', 'a2', 'a1'), task('plan', 'a3')];
    expect(shape(nestTasks(rows, self))).toEqual([
      ['read', 0, null],
      ['plan', 0, null],
    ]);
  });

  it('are each shown once even if they name one another', () => {
    const rows = [task('one', 'a1', 'a2'), task('two', 'a2', 'a1')];
    expect(nestTasks(rows, self)).toHaveLength(2);
  });

  it('leave rows that are not tasks where they are', () => {
    const rows: (BackgroundTask | string)[] = ['team', task('plan', 'a1')];
    const nested = nestTasks(rows, (row) => (typeof row === 'string' ? null : row));
    expect(nested.map(({ depth }) => depth)).toEqual([0, 0]);
  });
});

describe('what a running subagent does now', () => {
  const step = (id: string, tool: string): ToolChild => ({
    id,
    tool,
    input: { file_path: `/src/${id}.rs` },
    state: 'running',
    output: '',
  });

  it('is its latest call the panel lists, past the quiet ones', () => {
    const shown = { ...task('a', 'a1'), steps: [step('one', 'Read'), step('two', 'TodoWrite')] };
    expect(latestStep(shown)?.id).toBe('one');
    expect(latestStep(task('b', 'a2'))).toBeNull();
  });
});
