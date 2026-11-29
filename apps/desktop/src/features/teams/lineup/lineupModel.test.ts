import { describe, expect, it } from 'vitest';
import type { HostAgent, TeamActivity, TeamJob, TeamWorkerRest, TeamWorkerView } from '@/ipc/types';
import {
  candidatesFor,
  canEndRest,
  choiceSet,
  effortLevel,
  effortsFor,
  endRestOf,
  joinVerdict,
  laneNow,
  recentHandovers,
  restOf,
  seatChoices,
  seatStateOf,
  slotsOf,
  weeklyUseOf,
} from './lineupModel';
import { landing } from './useSeatReorder';

const NOW = Date.parse('2026-11-27T10:00:00Z');

function agent(patch: Partial<HostAgent>): HostAgent {
  return {
    id: 'a1',
    name: 'Agent',
    kind: 'codex',
    program: '/bin/agent',
    args: [],
    concurrency: 1,
    ...patch,
  };
}

function view(patch: Partial<TeamWorkerView>): TeamWorkerView {
  return {
    worker: { account: 'w' },
    name: 'Work',
    kind: 'account',
    state: 'available',
    running: [],
    assignments: [],
    ...patch,
  };
}

function job(patch: Partial<TeamJob> & Pick<TeamJob, 'id' | 'state'>): TeamJob {
  return {
    leader: 'l',
    number: 0,
    priority: 'normal',
    rank: 0,
    folder: '/f',
    helperName: '',
    title: patch.id,
    branch: '',
    worktree: '',
    createdAt: new Date(NOW - 60 * 60_000).toISOString(),
    updatedAt: new Date(NOW).toISOString(),
    place: { team: 'g1', role: 'coding' },
    ...patch,
  };
}

describe('what a member card shows', () => {
  it('puts the member’s own model and effort first, then the role’s, then an agent’s own', () => {
    const role = { model: 'opus', effort: 'high' };
    expect(seatChoices({ worker: { account: 'w' }, model: 'sonnet' }, role, undefined)).toEqual({
      model: { value: 'sonnet', isOwn: true },
      effort: { value: 'high', isOwn: false },
    });
    expect(seatChoices({ worker: { account: 'w' } }, {}, undefined)).toEqual({
      model: null,
      effort: null,
    });
    // A Claude Code agent takes the role's; another agent keeps its own.
    expect(
      seatChoices({ worker: { agent: 'a1' } }, role, agent({ kind: 'claude_code', model: 'haiku' }))
        .model,
    ).toEqual({ value: 'opus', isOwn: false });
    expect(
      seatChoices({ worker: { agent: 'a1' } }, role, agent({ model: 'gpt-5.5', effort: 'low' })),
    ).toEqual({
      model: { value: 'gpt-5.5', isOwn: false },
      effort: { value: 'low', isOwn: false },
    });
  });

  it('lights one bar per effort level, lowest first', () => {
    expect(['low', 'medium', 'high', 'xhigh', 'max'].map(effortLevel)).toEqual([1, 2, 3, 4, 5]);
    expect(effortLevel('turbo')).toBe(0);
  });

  it('rings a member by how it stands: paused and resting before running', () => {
    expect(seatStateOf(view({ state: 'held' }), 2)).toBe('paused');
    expect(seatStateOf(view({ state: 'five_hour_limit' }), 1)).toBe('resting');
    expect(seatStateOf(view({ state: 'signed_out' }), 0)).toBe('problem');
    expect(seatStateOf(view({ state: 'working' }), 0)).toBe('idle');
    expect(seatStateOf(view({}), 1)).toBe('working');
    expect(seatStateOf(undefined, 0)).toBe('idle');
  });

  it('takes the scheduler’s rest over the member view, and lets a rest just ended go', () => {
    const rest = (reason: TeamWorkerRest['reason']): TeamWorkerRest => ({
      agent: 'a1',
      name: 'Agent',
      reason,
    });
    expect(seatStateOf(view({}), 0, rest('quota'))).toBe('resting');
    expect(seatStateOf(view({}), 0, rest('start_failures'))).toBe('resting');
    expect(seatStateOf(view({}), 0, rest('held'))).toBe('paused');
    expect(seatStateOf(view({}), 0, rest('sign_in_ended'))).toBe('problem');
    expect(seatStateOf(view({}), 0, rest('memory_low'))).toBe('problem');
    // The rests are read and it has none: the view's `resting` is behind.
    expect(seatStateOf(view({ state: 'resting' }), 0, null)).toBe('idle');
    expect(seatStateOf(view({ state: 'resting' }), 0, undefined)).toBe('resting');
    expect(
      ['quota', 'start_failures', 'held', 'memory_low'].map((reason) =>
        canEndRest({ reason: reason as TeamWorkerRest['reason'] }),
      ),
    ).toEqual([true, true, false, false]);
  });

  it('finds a worker’s rest still under way', () => {
    const rests: TeamWorkerRest[] = [
      { helper: 'w', name: 'Work', reason: 'quota', until: new Date(NOW + 60_000).toISOString() },
      { agent: 'a1', name: 'Agent', reason: 'quota', until: new Date(NOW - 60_000).toISOString() },
    ];
    expect(restOf(rests, { account: 'w' }, NOW)).toMatchObject({ helper: 'w' });
    expect(restOf(rests, { agent: 'a1' }, NOW)).toBeNull();
    expect(restOf(undefined, { agent: 'a1' }, NOW)).toBeUndefined();
    expect(endRestOf({ account: 'w' })).toEqual({ helper: 'w' });
    expect(endRestOf({ agent: 'a1' })).toEqual({ agent: 'a1' });
  });

  it('shows concurrency as squares up to four, and as a count past that', () => {
    expect(slotsOf(2, 1)).toEqual({ kind: 'squares', total: 2, lit: 1 });
    expect(slotsOf(8, 3)).toEqual({ kind: 'count', total: 8, lit: 3 });
    expect(slotsOf(1, 5)).toEqual({ kind: 'squares', total: 1, lit: 1 });
  });

  it('underlines an account’s weekly usage, amber from 85%, and nothing for an agent', () => {
    const at = (usedPercent: number) =>
      view({ windows: [{ window: 'weekly', usedPercent, observedAt: '' }] });
    expect(weeklyUseOf(at(40), NOW)).toEqual({ percent: 40, isHigh: false });
    expect(weeklyUseOf(at(86), NOW)).toEqual({ percent: 86, isHigh: true });
    expect(weeklyUseOf(view({}), NOW)).toBeNull();
    expect(weeklyUseOf(view({ kind: 'codex' }), NOW)).toBeNull();
  });
});

describe('what the popover offers', () => {
  it('gives an account Claude Code’s models, the older ones apart, and every effort', () => {
    const set = choiceSet({ account: 'w' }, undefined, { isPending: false });
    expect(set.kind).toBe('claude');
    if (set.kind !== 'claude') return;
    expect(set.main.map((model) => model.value)).toEqual(['opus', 'sonnet', 'fable', 'haiku']);
    expect(set.more.map((model) => model.value)).toEqual([
      'claude-opus-5',
      'claude-sonnet-5',
      'claude-opus-4-8',
    ]);
    expect(effortsFor(set, 'haiku')).toEqual(['low', 'medium', 'high', 'xhigh', 'max']);
  });

  it('gives an agent what it offers, the efforts following the model in use', () => {
    const data = {
      models: [
        { id: 'big', label: 'Big', efforts: ['low', 'high'], isDefault: true },
        { id: 'quick', label: 'Quick', efforts: [], isDefault: false },
      ],
    };
    const set = choiceSet({ agent: 'a1' }, agent({}), { data, isPending: false });
    expect(set.kind).toBe('agent');
    expect(effortsFor(set, 'quick')).toEqual([]);
    // Nothing chosen: the agent's default model's efforts.
    expect(effortsFor(set, null)).toEqual(['low', 'high']);
  });

  it('says when an agent offers nothing, or cannot be asked', () => {
    expect(
      choiceSet({ agent: 'a1' }, agent({}), { data: { models: [] }, isPending: false }),
    ).toEqual({ kind: 'none', reason: 'empty' });
    expect(
      choiceSet({ agent: 'a1' }, agent({}), {
        data: { models: [], problem: 'not found' },
        isPending: false,
      }),
    ).toEqual({ kind: 'none', reason: 'unreadable', problem: 'not found' });
    expect(choiceSet({ agent: 'a1' }, agent({}), { isPending: true })).toEqual({
      kind: 'none',
      reason: 'loading',
    });
  });
});

describe('a lane’s 現在', () => {
  it('lists the tasks under way first, longest first, then those waiting and in review', () => {
    const now = laneNow(
      'g1',
      'coding',
      [
        job({ id: 'q', state: 'queued', rank: 1 }),
        job({ id: 'r', state: 'review' }),
        job({ id: 'w1', state: 'working', runStartedAt: new Date(NOW - 4 * 60_000).toISOString() }),
        job({
          id: 'w2',
          state: 'working',
          runStartedAt: new Date(NOW - 12 * 60_000).toISOString(),
        }),
        job({ id: 'done', state: 'done' }),
        job({ id: 'other', state: 'working', place: { team: 'g1', role: 'testing' } }),
      ],
      NOW,
    );
    expect(now).toMatchObject({ running: 2, queued: 1, review: 1, more: 1 });
    expect(now.items.map((item) => [item.id, item.minutes])).toEqual([
      ['w2', 12],
      ['w1', 4],
      ['q', null],
    ]);
  });

  it('says who took over from whom lately, newest first', () => {
    const entry = (seq: number, minutesAgo: number, role: string): TeamActivity => ({
      seq,
      at: new Date(NOW - minutesAgo * 60_000).toISOString(),
      role,
      worker: { worker: { account: 'h' }, name: 'Hiki' },
      what: {
        kind: 'handedOver',
        from: { worker: { account: 'l' }, name: 'Lucky' },
        cause: 'five_hour_limit',
        contextKept: true,
      },
    });
    expect(
      recentHandovers(
        [entry(1, 400, 'ops'), entry(2, 20, 'ops'), entry(3, 5, 'coding')],
        'ops',
        NOW,
      ),
    ).toEqual([{ seq: 2, from: 'Lucky', to: 'Hiki', cause: 'five_hour_limit' }]);
  });
});

describe('joining a role', () => {
  const role = {
    id: 'coding',
    members: [{ worker: { account: 'w' }, name: 'W', concurrency: 1, running: 0 }],
  };

  it('offers every account and agent not yet in it; 監工 takes accounts only', () => {
    const instances = [
      { instance: { id: 'w', name: 'Work' } },
      { instance: { id: 'p', name: 'Personal' } },
    ] as never;
    const agents = [agent({ id: 'a1', name: 'Codex' })];
    expect(candidatesFor(role, instances, agents)).toEqual({
      accounts: [{ worker: { account: 'p' }, name: 'Personal' }],
      agents: [{ worker: { agent: 'a1' }, name: 'Codex' }],
    });
    expect(candidatesFor({ id: 'lead', members: [] }, instances, agents).agents).toEqual([]);
  });

  it('refuses a drop of one already there, or of an agent on 監工', () => {
    expect(joinVerdict(role, { account: 'w' })).toBe('already');
    expect(joinVerdict({ id: 'lead', members: [] }, { agent: 'a1' })).toBe('leadTakesAccounts');
    expect(joinVerdict(role, { agent: 'a1' })).toBe('ok');
  });
});

describe('dragging a card in its lane', () => {
  const rects = [0, 1, 2].map((index) => ({
    left: index * 200,
    right: index * 200 + 184,
    top: 0,
    bottom: 80,
  }));

  it('lands before or after the nearest card, by its half', () => {
    expect(landing(rects, 0, 500, 40)).toMatchObject({ to: 2, after: true });
    expect(landing(rects, 0, 420, 40)).toMatchObject({ to: 1, after: false });
    expect(landing(rects, 2, 10, 40)).toMatchObject({ to: 0, after: false });
    expect(landing(rects, 1, 300, 40)).toMatchObject({ to: 1 });
  });
});
