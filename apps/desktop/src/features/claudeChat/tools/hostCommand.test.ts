import { describe, expect, it } from 'vitest';
import type { ToolItem } from '../chatModel';
import {
  exitCodeOnHost,
  hasFailedOnHost,
  hostJobState,
  isAnswerLost,
  isEndUntold,
  isLeftRunning,
  movedTo,
  saysHowItLeft,
  wasMoved,
  wasStoppedOnHost,
} from './hostCommand';
import cases from './hostCommand.cases.json';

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

  it('is read from its own words where the CLI put a long answer in a file', () => {
    const cut = (answer: string) =>
      `<persisted-output>\nOutput too large (58.6KB). Full output saved to: /home/me/.claude/projects/-work/s1/tool-results/toolu_1.txt\n\nPreview (first 2KB):\n${answer}\n...\n</persisted-output>`;
    const failed = cut('exit code 3 · 4.00 s\nstdout:\nerror: line 0');
    expect(hasFailedOnHost(run(failed))).toBe(true);
    expect(saysHowItLeft(failed)).toBe(true);
    expect(exitCodeOnHost(failed)).toBe(3);
    expect(hasFailedOnHost(run(cut('exit code 0 · 4.00 s\nstdout:\nexit code 1')))).toBe(false);
    const look = (answer: string) =>
      hostJobState(run(cut(answer), '', { tool: 'mcp__host__job_read', input: { job: 'j1' } }));
    expect(look('job j1: exited with code 2 · next offset 9')).toBe('failed');
    expect(look('job j1: running · next offset 9')).toBe('running');
  });

  it('is over without a word on how where the CLI gives its own words for the answer', () => {
    const instead =
      'Error: result (48,038 characters across 1,511 lines) exceeds maximum allowed tokens. Output has been saved to /home/me/a.txt.';
    expect(isEndUntold(run(instead))).toBe(true);
    expect(hasFailedOnHost(run(instead))).toBe(false);
    expect(isEndUntold(run('', 'pnpm test', { isBack: true }))).toBe(true);
    // Words of its own, one that runs on, a job, and a command in the account's own Linux.
    expect(isEndUntold(run('exit code 1 · 2 s', 'pnpm test', { isBack: true }))).toBe(false);
    expect(isEndUntold(run(`exit code 0 · 2 s\nstdout:\n${instead}`))).toBe(false);
    expect(isEndUntold(run('', 'pnpm test', { state: 'running' }))).toBe(false);
    expect(isEndUntold(run(instead, '', { tool: 'mcp__host__job_start' }))).toBe(false);
    expect(isEndUntold(run(instead, 'pnpm test', { tool: 'Bash', isBack: true }))).toBe(false);
  });

  it('did not fail when it ended well, or still runs', () => {
    expect(hasFailedOnHost(run('exit code 0 · 0.11 s\nstdout:\nexit code 1'))).toBe(false);
    expect(hasFailedOnHost(run('', 'pnpm test', { state: 'running' }))).toBe(false);
  });

  // The computer's own reader is held to the same table (`cm-chat`, translate/host_command.rs).
  const endOf = (item: ToolItem) =>
    hasFailedOnHost(item) ? 'failed' : isEndUntold(item) ? 'unknown' : 'done';
  const each = (table: Record<string, string[]>) =>
    Object.entries(table).flatMap(([end, texts]) => texts.map((text) => [end, text] as const));

  it.each(each(cases.answers))(
    'is %s when it went on in the background and says %j',
    (end, said) => {
      expect(endOf(run(said, 'pnpm test', { isBack: true }))).toBe(end);
    },
  );

  it.each(each(cases.leftWith1))('is %s when it left with 1: %j', (end, command) => {
    expect(endOf(run('exit code 1 · 0.02 s', command))).toBe(end);
    // Any other code is what it says.
    expect(endOf(run('exit code 0 · 0.02 s', command))).toBe('done');
    expect(endOf(run('exit code 2 · 0.02 s', command))).toBe('failed');
  });

  it('failed when it left with 1 and nobody knows what it ran', () => {
    for (const input of [null, {}, { truncated: '{"command":"grep' }]) {
      expect(endOf(run('exit code 1 · 0.02 s', '', { input }))).toBe('failed');
    }
  });

  it('has its answer here though nobody can say whose the 1 is', () => {
    const both = run('exit code 1 · 9.00 s', 'pnpm test && grep x log', { isBack: true });
    expect([isEndUntold(both), isAnswerLost(both)]).toEqual([true, false]);
    const lost = run('', 'pnpm test', { isBack: true });
    expect([isEndUntold(lost), isAnswerLost(lost)]).toEqual([true, true]);
  });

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

  it.each([
    'MCP tool "host/run" is still running after 120s. It was moved to the background as task k1a and keeps running; to stop it, use TaskStop.',
    'MCP tool "host/run" was moved to the background as task k1a. You can keep working in the meantime.',
    'MCP tool "host/run" was moved to the background as task k1a so that a message that arrived while it was running can reach you.',
  ])('knows the task the CLI moved it to from %j', (output) => {
    expect(movedTo(run(output))).toBe('k1a');
    expect(isLeftRunning(run(output))).toBe(true);
    // Over there: what it gave back stands in the place of those words.
    const back = run('exit code 1 · 2 s', 'pnpm test', { isBack: true });
    expect([wasMoved(back), isLeftRunning(back), hasFailedOnHost(back)]).toEqual([
      true,
      false,
      true,
    ]);
  });

  it.each([
    'Command running in background with ID: b1a. Output is being written to: /tmp/b1a.output.',
    'step 1\nCommand did not complete within its 5s timeout and was moved to the background (ID: b1a). Output is being written to: /tmp/b1a.output.',
    'Command did not complete within its 10m 0s timeout and was moved to the background (ID: b1a). It is running now.\n',
    'Command was manually backgrounded by user with ID: b1a. Output is being written to: /tmp/b1a.output.',
    'Command was moved to the background (ID: b1a) after running for 12s so that a message can reach you.',
  ])('knows it of a command in the account’s own Linux too: %j', (output) => {
    const call = run(output, 'pnpm test', { tool: 'Bash' });
    expect(movedTo(call)).toBe('b1a');
    expect(isLeftRunning(call)).toBe(true);
    // Said by a file it read, not by the CLI at its end.
    expect(isLeftRunning({ ...call, output: `${output.trim()}\nok` })).toBe(false);
    expect(isLeftRunning({ ...call, tool: 'mcp__host__run' })).toBe(false);
  });

  it('says nothing of another tool, whose words are its own', () => {
    expect(hasFailedOnHost(run('exit code 1', 'x', { tool: 'Bash' }))).toBe(false);
    expect(wasStoppedOnHost(run('job j1: ended · next offset 9', 'x', { tool: 'Bash' }))).toBe(
      false,
    );
  });
});
