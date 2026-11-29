import { describe, expect, it } from 'vitest';
import { ids } from '@/ipc/mock/fixtures';
import { sampleJobs } from '@/ipc/mock/teamSamples';
import type { TeamAcceptance, TeamJob, TeamJobState, TeamQuestionTo } from '@/ipc/types';
import {
  accountsIn,
  type BoardContext,
  boardSections,
  bulkTargets,
  filterJobs,
  inChip,
  initialJob,
  isWorktreeQueued,
  NO_CONTEXT,
  NO_FILTERS,
  needsYouReason,
  sectionOf,
  stageOf,
  stateCounts,
  visibleSections,
} from './boardModel';

const jobs = sampleJobs(Date.parse('2026-11-13T10:00:00Z'));
const idsOf = (list: readonly { id: string }[]) => list.map((job) => job.id);

describe('the collaboration task list', () => {
  it('pins what needs the person, then groups by state: at work, to review, the queue…', () => {
    const sections = boardSections(jobs);
    expect(idsOf(sections.running)).toEqual(['ta1x7', 't7k2a', 'tn2w5', 'tq5s1']);
    expect(idsOf(sections.paused)).toEqual(['t9m4c']);
    expect(idsOf(sections.attention)).toEqual(['tf4l1', 'ta3f9']);
    expect(idsOf(sections.failed)).toEqual([]);
    expect(idsOf(sections.done)).toEqual(['t3q9b', 'ta2d4', 'tl0ng']);
    expect(idsOf(sections.cancelled)).toEqual(['tc8x2']);
  });

  it('keeps a task waiting for its worktree among the work under way, said as queued', () => {
    const queued: TeamJob = {
      ...(jobs.find((job) => job.id === 't7k2a') as TeamJob),
      id: 'wq',
      state: 'starting',
      noteKind: 'worktree_queued',
      worktreeQueue: { reason: 'repository', ahead: 1 },
    };
    expect(isWorktreeQueued(queued)).toBe(true);
    expect(stageOf(queued)).toBe('running');
    expect(needsYouReason(queued)).toBeNull();
    expect(isWorktreeQueued({ ...queued, noteKind: 'starting' })).toBe(false);
    expect(isWorktreeQueued({ ...queued, state: 'working' })).toBe(false);
  });

  it('counts each stage for its chip, and what needs the person across them', () => {
    expect(stateCounts(jobs)).toEqual({
      attention: 2,
      running: 4,
      review: 0,
      queued: 0,
      changes: 0,
      paused: 1,
      failed: 2,
      done: 3,
      cancelled: 1,
    });
  });

  it('counts a review that waits on the person as 待驗收 too, as the sidebar shows it', () => {
    const review: TeamJob = {
      ...(jobs.find((job) => job.id === 't7k2a') as TeamJob),
      id: 'r1',
      state: 'review',
      conversation: undefined,
    };
    expect(needsYouReason(review)).toEqual({ kind: 'noConversation' });
    expect(stageOf(review)).toBe('review');
    const counts = stateCounts([review]);
    expect([counts.review, counts.attention]).toEqual([1, 1]);
    const chosen = visibleSections([review], { ...NO_FILTERS, section: 'review' });
    expect(chosen.map((entry) => entry.section)).toEqual(['attention']);
    expect(idsOf(chosen[0]?.jobs ?? [])).toEqual(['r1']);
    expect(inChip(review, 'review') && inChip(review, 'attention')).toBe(true);
  });

  it('keeps only what the chosen chip counts, and picks what needs a look first to show', () => {
    const all = visibleSections(jobs, NO_FILTERS);
    expect(all.map((entry) => entry.section)).toEqual([
      'attention',
      'running',
      'paused',
      'done',
      'cancelled',
    ]);
    expect(initialJob(all)?.id).toBe('tf4l1');
    const running = visibleSections(jobs, { ...NO_FILTERS, section: 'running' });
    expect(running.map((entry) => entry.section)).toEqual(['running']);
    expect(initialJob(running)?.id).toBe('ta1x7');
    const ended = visibleSections(jobs, { ...NO_FILTERS, section: 'done' });
    expect(initialJob(ended)?.id).toBe('t3q9b');
    const failed = visibleSections(jobs, { ...NO_FILTERS, section: 'failed' });
    expect(failed.map((entry) => entry.section)).toEqual(['attention']);
    expect(idsOf(failed[0]?.jobs ?? [])).toEqual(['tf4l1', 'ta3f9']);
    expect(initialJob(visibleSections(jobs, { ...NO_FILTERS, query: 'nothing like it' }))).toBe(
      undefined,
    );
  });

  it('filters by leader and by collaborator, accounts and agents alike', () => {
    expect(idsOf(filterJobs(jobs, { ...NO_FILTERS, leader: ids.clientA }))).toEqual([
      'tn2w5',
      'tf4l1',
      'ta2d4',
      'tq5s1',
    ]);
    expect(
      idsOf(filterJobs(jobs, { ...NO_FILTERS, leader: ids.work, helper: ids.personal })),
    ).toEqual(['t7k2a', 't9m4c']);
    expect(idsOf(filterJobs(jobs, { ...NO_FILTERS, helper: 'agent:a1cx' }))).toEqual([
      'ta1x7',
      'ta2d4',
    ]);
    expect(accountsIn(jobs, 'leader')).toEqual([ids.clientA, ids.work]);
    expect(accountsIn(jobs, 'helper')).toContain('agent:a2cl');
  });

  it('finds words in titles and branches, whatever their case', () => {
    expect(idsOf(filterJobs(jobs, { ...NO_FILTERS, query: 'api' }))).toEqual([
      'tf4l1',
      't3q9b',
      'ta1x7',
    ]);
    expect(idsOf(filterJobs(jobs, { ...NO_FILTERS, query: ' CM/CODEX ' }))).toEqual([
      'ta1x7',
      'ta2d4',
    ]);
  });

  it('offers to pause what is at work and resume what is paused', () => {
    const targets = bulkTargets(jobs);
    expect(idsOf(targets.pausable)).toEqual(['tn2w5', 't7k2a', 'ta1x7', 'tq5s1']);
    expect(idsOf(targets.resumable)).toEqual(['t9m4c']);
  });

  describe('a task whose worker asked a question', () => {
    const now = Date.parse('2026-11-13T10:00:00Z');
    const asking = (
      to: TeamQuestionTo,
      minutesAgo: number,
      state: TeamJobState = 'waiting_answer',
    ): TeamJob => ({
      ...(jobs.find((job) => job.id === 't7k2a') as TeamJob),
      id: `ask-${to}`,
      state,
      question: {
        id: 'q1',
        to,
        kind: 'decision',
        question: 'Which key?',
        askedAt: new Date(now - minutesAgo * 60_000).toISOString(),
      },
    });
    const context = { ...NO_CONTEXT, now };

    it('needs the person when the question is theirs, from the moment the run stops', () => {
      for (const state of ['waiting_answer', 'pausing'] as const) {
        const job = asking('owner', 1, state);
        expect(needsYouReason(job, context)).toEqual({ kind: 'question', to: 'owner' });
        expect(sectionOf(job, context)).toBe('attention');
      }
      const sections = boardSections([asking('owner', 1)], context);
      expect(idsOf(sections.attention)).toEqual(['ask-owner']);
    });

    it('stays with the work under way while the main account answers, unless it waits long', () => {
      const soon = asking('main', 5);
      expect(needsYouReason(soon, context)).toBeNull();
      expect(sectionOf(soon, context)).toBe('running');
      expect(stateCounts([soon], context).running).toBe(1);
      const late = asking('main', 31);
      expect(needsYouReason(late, context)).toEqual({ kind: 'question', to: 'main' });
      expect(sectionOf(late, context)).toBe('attention');
    });
  });

  it('gives every state a group, and says so loudly when one has none', () => {
    const base = jobs.find((job) => job.id === 't7k2a') as TeamJob;
    const states: TeamJobState[] = [
      'queued',
      'starting',
      'working',
      'waiting_answer',
      'pausing',
      'paused',
      'review',
      'changes_requested',
      'done',
      'failed',
      'cancelled',
    ];
    const all = states.map((state, index) => ({ ...base, id: `s${index}`, state }));
    const sections = boardSections(all);
    expect(Object.values(sections).flat()).toHaveLength(states.length);
    const unknown = { ...base, state: 'archived' as TeamJobState };
    expect(() => sectionOf(unknown)).toThrow(/archived/);
    expect(() => boardSections([unknown])).toThrow();
  });

  it('asks the person about a wait only when nobody can take the task, and knows every reason', () => {
    const base = {
      ...(jobs.find((job) => job.id === 't7k2a') as TeamJob),
      state: 'queued' as const,
    };
    const waiting = (reason: string) => ({ ...base, waiting: { reason } }) as unknown as TeamJob;
    expect(needsYouReason(waiting('no_eligible_worker'))).toEqual({ kind: 'noEligibleWorker' });
    expect(needsYouReason(waiting('worker_unavailable'))).toEqual({ kind: 'workerUnavailable' });
    for (const reason of [
      'dependencies',
      'factory_paused',
      'workers_busy',
      'rate_limited',
      // It starts by itself once this Mac has fewer files open.
      'open_files_limit',
    ]) {
      expect(needsYouReason(waiting(reason))).toBeNull();
    }
    expect(() => needsYouReason(waiting('brand_new'))).toThrow(/brand_new/);
  });

  it('tells a review held for 桌面版 apart from one that stopped', () => {
    const review: TeamJob = {
      ...(jobs.find((job) => job.id === 't7k2a') as TeamJob),
      state: 'review',
      conversation: 'D1',
      fromDesktop: true,
    };
    const held = (reason: TeamAcceptance['reason']): BoardContext => ({
      ...NO_CONTEXT,
      stoppedReviews: new Map([
        ['D1', { leader: ids.work, conversation: 'D1', state: 'held', jobs: [review.id], reason }],
      ]),
    });
    expect(needsYouReason(review, held('conversation_in_desktop'))).toEqual({ kind: 'inDesktop' });
    expect(needsYouReason(review, held('loop_guard'))).toMatchObject({ kind: 'reviewStopped' });
    expect(sectionOf(review, held('conversation_in_desktop'))).toBe('attention');
    expect(needsYouReason({ ...review, reviewing: true }, held('conversation_in_desktop'))).toBe(
      null,
    );
    expect(needsYouReason(review)).toBeNull();
  });
});

describe('a task waiting on a suggestion card', () => {
  it('needs the person while its card is open, not once they put it aside', () => {
    const onCard = {
      ...(jobs[0] as TeamJob),
      state: 'queued' as const,
      waiting: { reason: 'needs_owner' as const },
      place: {
        team: 'g1',
        role: 'r1',
        placement: { step: 'needs_owner' as const, suggestion: 's1', at: '2026-11-27T10:00:00Z' },
      },
    };
    expect(needsYouReason(onCard)).toEqual({ kind: 'noEligibleWorker' });
    expect(needsYouReason(onCard, { ...NO_CONTEXT, openCards: new Set(['s1']) })).toEqual({
      kind: 'noEligibleWorker',
    });
    expect(needsYouReason(onCard, { ...NO_CONTEXT, openCards: new Set() })).toBeNull();
  });
});
