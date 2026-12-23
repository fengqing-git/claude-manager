import { describe, expect, it } from 'vitest';
import {
  type BackgroundTask,
  clearFinished,
  exitOf,
  plainOutput,
  revealTasks,
  taskDuration,
  taskKindOf,
} from './taskModel';

const shell = (id = 'call', cliId: string | null = 'shell-1'): BackgroundTask => ({
  id,
  kind: 'shell',
  title: 'Build',
  detail: '',
  command: 'make\nmore',
  state: 'running',
  isBackground: true,
  startedAt: 1000,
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
});

describe('taskKindOf', () => {
  it('knows calls that start something on the side', () => {
    expect(taskKindOf('Agent', {})).toBe('agent');
    expect(taskKindOf('Task', {})).toBe('agent');
    expect(taskKindOf('Monitor', {})).toBe('monitor');
    expect(taskKindOf('Workflow', {})).toBe('workflow');
    expect(taskKindOf('Bash', { run_in_background: true })).toBe('shell');
  });

  it('leaves plain calls alone, including a command that only might go there', () => {
    expect(taskKindOf('Bash', { command: 'ls' })).toBeNull();
    expect(taskKindOf('Bash', { run_in_background: 'true' })).toBeNull();
    expect(taskKindOf('Read', {})).toBeNull();
  });
});

describe('the list as a whole', () => {
  it('clears only what has finished, and brings a cleared one back on request', () => {
    const done = { ...shell('old'), state: 'done' as const };
    const cleared = clearFinished([done, shell()]);
    expect(cleared.map((task) => task.isCleared)).toEqual([true, false]);
    expect(revealTasks(cleared, ['old'])[0]?.isCleared).toBe(false);
  });
});

describe('reading a task', () => {
  it('counts up while running and stops at the end', () => {
    expect(taskDuration(shell(), 4000)).toBe(3000);
    expect(taskDuration({ ...shell(), endedAt: 2000 }, 9000)).toBe(1000);
  });

  it('says nothing of how long a saved one took', () => {
    expect(taskDuration({ ...shell(), startedAt: null }, 9000)).toBeNull();
  });

  it('reads a command’s output without its color codes or the lines it redrew', () => {
    expect(plainOutput('\u001b[32mok\u001b[0m done')).toBe('ok done');
    expect(plainOutput('\u001b]0;title\u0007text')).toBe('text');
    expect(plainOutput('10%\r50%\r100%\nnext\r\n')).toBe('100%\nnext\n');
  });

  it('finds the exit code in the CLI’s line', () => {
    expect(exitOf('Background command "x" completed (exit code 0)')).toEqual({ code: 0, note: '' });
    expect(exitOf('Background command "x" completed (exit code 1: No matches found)')).toEqual({
      code: 1,
      note: 'No matches found',
    });
    expect(exitOf('Background command "x" failed with exit code 5')).toEqual({ code: 5, note: '' });
    expect(exitOf('Agent "x" completed')).toBeNull();
  });
});
