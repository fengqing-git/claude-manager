// Workers that take no new tasks for now, as the daemon's scheduler rests them: an account near
// or at a usage limit until that window resets, an agent whose last runs failed as they started
// or whose last message said its usage ran out.
import type { Methods } from '../methods';
import type { EndTeamRest, TeamRestReason, TeamWorkerRest } from '../types';
import { ids } from './fixtures';
import type { MockRuntime } from './runtime';
import { personalReset, quotaOf } from './teamQuota';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;

/** What a person may end early; holds stay until what holds them is over. */
const ENDS_EARLY: readonly TeamRestReason[] = ['quota', 'start_failures'];

/**
 * Personal's 5-hour window is nearly full for two hours and Research's weekly limit lasts three
 * days (as `sampleQuota` says); Aider rests a few minutes after failed starts, and Goose's
 * provider said its usage is back in four days.
 */
export function sampleRests(now: number): TeamWorkerRest[] {
  return [
    {
      agent: 'a3ai',
      name: '本機 Aider（長上下文實驗設定，比較慢但比較仔細）',
      until: new Date(now + 8 * MINUTE).toISOString(),
      reason: 'start_failures',
    },
    {
      agent: 'a4gs',
      name: 'Goose',
      until: new Date(now + 4 * DAY).toISOString(),
      reason: 'quota',
    },
    {
      helper: ids.personal,
      name: 'Personal',
      until: personalReset(now),
      reason: 'quota',
      window: 'five_hour',
    },
    {
      helper: ids.research,
      name: 'Research',
      until: new Date(now + 3 * DAY).toISOString(),
      reason: 'quota',
      window: 'weekly',
    },
  ];
}

export class MockRests {
  private rests: TeamWorkerRest[] = [];

  constructor(private readonly runtime: MockRuntime) {}

  /** Replaces who rests, and tells every window. */
  set(rests: TeamWorkerRest[]): void {
    this.rests = structuredClone(rests);
    this.runtime.emit({ event: 'team.rests', data: structuredClone(this.rests) });
  }

  /**
   * Ends the worker's usage-limit or failed-start rest, as `team.endRest` and a passing
   * `team.checkAgent` do; an account's reached limit is lifted with it.
   */
  end(worker: EndTeamRest): void {
    const isOwn = (rest: TeamWorkerRest) =>
      worker.helper !== undefined ? rest.helper === worker.helper : rest.agent === worker.agent;
    const kept = this.rests.filter((rest) => !(isOwn(rest) && ENDS_EARLY.includes(rest.reason)));
    if (kept.length !== this.rests.length) this.set(kept);
    if (worker.helper !== undefined) quotaOf(this.runtime).lift(worker.helper);
  }

  handlers() {
    return {
      'team.rests': () => structuredClone(this.rests),
      'team.endRest': (worker) => {
        if ((worker.helper === undefined) === (worker.agent === undefined)) {
          this.runtime.fail('invalid_request', 'name the account or the agent, not both');
        }
        this.end(worker);
        return structuredClone(this.rests);
      },
    } satisfies {
      'team.rests': Handler<'team.rests'>;
      'team.endRest': Handler<'team.endRest'>;
    };
  }
}

const kept = new WeakMap<MockRuntime, MockRests>();

export function restsOf(runtime: MockRuntime): MockRests {
  let rests = kept.get(runtime);
  if (!rests) {
    rests = new MockRests(runtime);
    kept.set(runtime, rests);
  }
  return rests;
}
