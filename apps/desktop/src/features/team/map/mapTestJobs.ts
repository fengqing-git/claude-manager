// Tasks for the map's tests: built by hand, and a large deterministic set.
import type { TeamJob, TeamJobState } from '@/ipc/types';

export const LEADER = 'leader-1';
const BASE = Date.parse('2026-11-20T08:00:00Z');

export function mapJob(id: string, patch: Partial<TeamJob> = {}): TeamJob {
  const createdAt = new Date(BASE + (patch.number ?? 0) * 60_000).toISOString();
  return {
    id,
    leader: LEADER,
    number: 0,
    priority: 'normal',
    rank: 0,
    folder: '/Users/me/Developer/app',
    helper: 'helper-1',
    helperName: 'Helper',
    title: `Task ${id}`,
    state: 'queued',
    branch: '',
    worktree: '',
    createdAt,
    updatedAt: createdAt,
    ...patch,
  };
}

const STATES: readonly TeamJobState[] = [
  'working',
  'done',
  'done',
  'queued',
  'review',
  'done',
  'starting',
  'failed',
  'changes_requested',
  'paused',
  'done',
  'cancelled',
  'waiting_answer',
];

/** `count` tasks over `goals` conversations, the same every time. */
export function manyJobs(count: number, goals: number): TeamJob[] {
  return Array.from({ length: count }, (_, index) => {
    const state = STATES[(index * 7) % STATES.length] ?? 'queued';
    const goal = (index * 5) % goals;
    return mapJob(`j${String(index).padStart(3, '0')}`, {
      number: index,
      state,
      conversation:
        goal === 0 ? undefined : `0192f7a0-0000-7000-8000-${String(goal).padStart(12, '0')}`,
      title: `${index % 3 === 0 ? '整理' : 'Fix the'} task number ${index}`,
      ...(state === 'waiting_answer'
        ? {
            question: {
              id: `q${index}`,
              to: 'owner',
              kind: 'decision',
              question: 'Which one?',
              askedAt: new Date(BASE).toISOString(),
            },
          }
        : {}),
    });
  });
}

/** `perGoal` tasks in each of `goals` conversations, every goal with work still open. */
export function jobsInGoals(goals: number, perGoal: number): TeamJob[] {
  return Array.from({ length: goals * perGoal }, (_, index) => {
    const goal = index % goals;
    const state = STATES[(index * 3 + goal) % STATES.length] ?? 'queued';
    return mapJob(`g${String(index).padStart(4, '0')}`, {
      number: index,
      state: index < goals ? 'working' : state === 'waiting_answer' ? 'review' : state,
      conversation: `0192f7a0-0000-7000-8000-${String(goal + 1).padStart(12, '0')}`,
      title: `Goal ${goal} task ${index}`,
    });
  });
}
