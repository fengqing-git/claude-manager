import { describe, expect, it } from 'vitest';
import type { ToolItem } from '../chatModel';
import { hasFailedOnHost, hostJobState, isLeftRunning, wasStoppedOnHost } from './hostCommand';

function run(output: string, command = 'pnpm test', patch: Partial<ToolItem> = {}): ToolItem {
  return {
    kind: 'tool',
    id: 'a',
    tool: 'mcp__host__run',
    input: { command },
    state: 'done',
    output,
    ...patch,
  };
}

describe('a command on the computer', () => {
  it.each([
    'exit code 101 · 1.20 s\nstderr:\nerror[E0308]',
    'exit code -1 · 0.10 s',
    'killed by signal 9 · 3.00 s',
    'timed out after 120 s; it and what it started were stopped · 120.00 s',
  ])('failed when it says %j', (output) => {
    expect(hasFailedOnHost(run(output))).toBe(true);
  });

  it('did not fail when it ended well, or still runs', () => {
    expect(hasFailedOnHost(run('exit code 0 · 0.11 s\nstdout:\nexit code 1'))).toBe(false);
    expect(hasFailedOnHost(run('', 'pnpm test', { state: 'running' }))).toBe(false);
  });

  it.each([
    'grep -rn nothing src',
    'cd src && git log | /usr/bin/grep x',
    'grep -n "one\\|two" a.txt',
    "rg 'a && b; c' src",
    'LC_ALL=C grep x a.txt',
    'git -C ../other grep -n "x"',
    'diff a.txt b.txt',
  ])('did not fail for a look that found nothing: %s', (command) => {
    expect(hasFailedOnHost(run('exit code 1 · 0.02 s', command))).toBe(false);
    expect(hasFailedOnHost(run('exit code 2 · 0.02 s', command))).toBe(true);
  });

  it.each(['grep x a.txt; pnpm test', 'echo grep && false', 'git push'])(
    'failed when what came last did more than look: %s',
    (command) => {
      expect(hasFailedOnHost(run('exit code 1 · 0.02 s', command))).toBe(true);
    },
  );

  const job = (state: string) =>
    run(`job j1: ${state} · next offset 9\nexited with code 1`, '', {
      tool: 'mcp__host__job_read',
      input: { job: 'j1' },
    });

  it.each([
    'exited with code 1',
    'exited with code 128',
    'exited with code 134',
    'exited with code 139',
    'killed by signal 11',
    'killed by signal 6',
  ])('fails with the job a call asked after, when that says %j', (state) => {
    expect(hasFailedOnHost(job(state))).toBe(true);
    expect(wasStoppedOnHost(job(state))).toBe(false);
  });

  it.each([
    'killed by signal 15',
    'killed by signal 9',
    'exited with code 129',
    'exited with code 130',
    'exited with code 137',
    'exited with code 143',
    'stopped',
    'ended',
  ])('was stopped, neither done nor failed, with a job that says %j', (state) => {
    expect(hasFailedOnHost(job(state))).toBe(false);
    expect(wasStoppedOnHost(job(state))).toBe(true);
  });

  it.each(['running', 'exited with code 0'])('did well with a job that is %s', (state) => {
    expect(hasFailedOnHost(job(state))).toBe(false);
    expect(wasStoppedOnHost(job(state))).toBe(false);
  });

  it('knows how the job a call asked after stood, and nothing of any other call', () => {
    const states = ['running', 'exited with code 0', 'exited with code 1', 'killed by signal 15'];
    expect(states.map((state) => hostJobState(job(state)))).toEqual([
      'running',
      'done',
      'failed',
      'stopped',
    ]);
    expect(hostJobState(run('exit code 1 · 2 s'))).toBeNull();
    expect(hostJobState({ ...job('running'), state: 'running' })).toBeNull();
  });

  it.each(['run', 'job_start'])('was left running when the CLI moved the %s away', (name) => {
    const moved =
      `MCP tool "host/${name}" is still running after 120s. It was moved to the background as ` +
      "task k1 and keeps running; you'll receive a notification with the result when it completes.";
    const call = run(moved, 'pnpm install', { tool: `mcp__host__${name}` });
    expect(isLeftRunning(call)).toBe(true);
    expect(hasFailedOnHost(call)).toBe(false);
    expect(isLeftRunning({ ...call, state: 'running' })).toBe(false);
    expect(isLeftRunning({ ...call, tool: 'mcp__files__read' })).toBe(false);
    expect(isLeftRunning({ ...call, output: `exit code 0 · 1 s\nstdout:\n${moved}` })).toBe(false);
  });

  it('says nothing of another tool, whose words are its own', () => {
    expect(hasFailedOnHost(run('exit code 1', 'x', { tool: 'Bash' }))).toBe(false);
    expect(wasStoppedOnHost(run('job j1: ended · next offset 9', 'x', { tool: 'Bash' }))).toBe(
      false,
    );
  });
});
