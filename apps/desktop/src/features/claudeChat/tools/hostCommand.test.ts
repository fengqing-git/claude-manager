import { describe, expect, it } from 'vitest';
import type { ToolItem } from '../chatModel';
import { hasFailedOnHost } from './hostCommand';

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

  it('fails with the job a call asked after, not with one that runs or was stopped', () => {
    const read = (output: string) =>
      hasFailedOnHost(run(output, '', { tool: 'mcp__host__job_read', input: { job: 'j1' } }));
    expect(read('job j1: exited with code 1 · next offset 9\n1 failed')).toBe(true);
    for (const state of ['running', 'exited with code 0', 'killed by signal 15', 'stopped']) {
      expect(read(`job j1: ${state} · next offset 9\nexited with code 1`), state).toBe(false);
    }
  });

  it('says nothing of another tool, whose words are its own', () => {
    expect(hasFailedOnHost(run('exit code 1', 'x', { tool: 'Bash' }))).toBe(false);
  });
});
