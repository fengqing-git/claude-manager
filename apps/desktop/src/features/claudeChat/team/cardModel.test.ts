import { describe, expect, it } from 'vitest';
import type { TeamJob } from '@/ipc/types';
import type { ToolChild } from '../chatModel';
import { cardView } from './cardModel';

const job: TeamJob = {
  id: 't7k2a',
  leader: 'leader',
  number: 1,
  priority: 'normal',
  rank: 0,
  folder: '/Users/me/app',
  helper: 'helper',
  helperName: 'Lucky',
  title: '修正登入',
  state: 'working',
  branch: 'cm/lucky/t7k2a',
  worktree: '/repo/.claude/worktrees/cm-lucky-t7k2a',
  createdAt: '2026-11-13T08:00:00Z',
  updatedAt: '2026-11-13T08:01:00Z',
};

function delegate(state: ToolChild['state'], output: string): ToolChild {
  return { id: 'call', tool: 'mcp__team__delegate', input: {}, state, output };
}

describe('the task card', () => {
  it('waits for the answer, then for the task list, then follows the task', () => {
    const reply = '{"job":"t7k2a","branch":"cm/lucky/t7k2a","state":"starting"}';
    expect(cardView(delegate('running', ''), [job]).kind).toBe('sending');
    expect(cardView(delegate('done', reply), undefined)).toMatchObject({
      kind: 'waiting',
      reply: { job: 't7k2a' },
    });
    expect(cardView(delegate('done', reply), [job])).toMatchObject({ kind: 'job', job });
  });

  it('says so when the daemon no longer keeps the task', () => {
    expect(cardView(delegate('done', '{"job":"t7k2a"}'), [])).toMatchObject({
      kind: 'cleared',
      reply: { job: 't7k2a', branch: null },
    });
  });

  it('shows a refusal in the daemon’s words, and an answer without a task as unreadable', () => {
    expect(cardView(delegate('error', '{"error":"Lucky is not on the list"}'), [job])).toEqual({
      kind: 'refused',
      reason: 'Lucky is not on the list',
    });
    expect(cardView(delegate('done', 'ok'), [job])).toEqual({ kind: 'unreadable' });
  });
});
