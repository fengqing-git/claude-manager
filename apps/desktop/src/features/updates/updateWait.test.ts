import { describe, expect, it } from 'vitest';
import type { ChatInProgress } from './chatsInProgress';
import {
  minutesLeft,
  REQUIRED_WAIT_LIMIT_MS,
  requireNow,
  SETTLE_MS,
  startWaiting,
  stepWaiting,
  type UpdateWait,
  WAIT_LIMIT_MS,
  type Waiting,
} from './updateWait';

const working = (tabId: string): ChatInProgress => ({ tabId, slot: 1, work: 'working' });
const asking = (tabId: string): ChatInProgress => ({ tabId, slot: 1, work: 'waiting' });
const nothingQueued = () => false;

/** Steps the wait at each time with the chats as they are then; stops once it installs. */
function play(
  wait: Waiting,
  steps: [at: number, chats: ChatInProgress[], queued?: string[]][],
): { wait: UpdateWait; installedAt: number | null } {
  let current: UpdateWait = wait;
  for (const [at, chats, queued = []] of steps) {
    if (current.kind !== 'waiting') break;
    const step = stepWaiting(current, at, chats, (tabId) => queued.includes(tabId));
    if (step.install) return { wait: current, installedAt: at };
    current = step.wait;
  }
  return { wait: current, installedAt: null };
}

describe('the wait for turns to end', () => {
  it('waits for the turns at work then, and lets the questions go', () => {
    const wait = startWaiting('0.2.0', false, [working('a'), working('b'), asking('c')], 1000);
    expect(wait).toMatchObject({
      awaited: ['a', 'b'],
      excused: ['c'],
      ended: [],
      deadline: 1000 + WAIT_LIMIT_MS,
    });
    expect(startWaiting('0.2.0', true, [], 1000).deadline).toBe(1000 + REQUIRED_WAIT_LIMIT_MS);
  });

  it('installs a moment after the last awaited turn ends, not before', () => {
    const wait = startWaiting('0.2.0', false, [working('a'), working('b'), asking('c')], 0);
    const { installedAt } = play(wait, [
      [1000, [working('a'), working('b'), asking('c')]],
      [2000, [working('b'), asking('c')]],
      [3000, [asking('c')]],
      [3000 + SETTLE_MS - 1, [asking('c')]],
      [3000 + SETTLE_MS, [asking('c')]],
    ]);
    expect(installedAt).toBe(3000 + SETTLE_MS);
  });

  it('keeps waiting through a question the turn asks, unless the update is required', () => {
    const steps: [number, ChatInProgress[]][] = [
      [1000, [asking('a')]],
      [1000 + SETTLE_MS, [asking('a')]],
    ];
    expect(play(startWaiting('0.2.0', false, [working('a')], 0), steps).installedAt).toBeNull();
    expect(play(startWaiting('0.2.0', true, [working('a')], 0), steps).installedAt).toBe(
      1000 + SETTLE_MS,
    );
  });

  it('keeps waiting while messages wait to be sent after the turn', () => {
    const wait = startWaiting('0.2.0', false, [working('a')], 0);
    const queued = play(wait, [
      [1000, [], ['a']],
      [1000 + SETTLE_MS, [], ['a']],
      [5000, [working('a')]],
    ]);
    expect(queued).toMatchObject({ installedAt: null, wait: { kind: 'waiting', ended: [] } });
    const done = play(queued.wait as Waiting, [
      [9000, []],
      [9000 + SETTLE_MS, []],
    ]);
    expect(done.installedAt).toBe(9000 + SETTLE_MS);
  });

  it('asks again when other work started meanwhile, but not for a question it let go', () => {
    const wait = startWaiting('0.2.0', false, [working('a'), asking('c')], 0);
    const newTurn = play(wait, [
      [1000, [working('n'), asking('c')]],
      [1000 + SETTLE_MS, [working('n'), asking('c')]],
    ]);
    expect(newTurn).toMatchObject({
      installedAt: null,
      wait: { kind: 'stopped', reason: 'newWork' },
    });

    const newQuestion = play(wait, [
      [1000, [asking('n')]],
      [1000 + SETTLE_MS, [asking('n')]],
    ]);
    expect(newQuestion.wait).toMatchObject({ kind: 'stopped', reason: 'newWork' });

    const answered = play(wait, [
      [1000, [working('c')]],
      [1000 + SETTLE_MS, [working('c')]],
    ]);
    expect(answered.wait).toMatchObject({ kind: 'stopped', reason: 'newWork' });

    // A tab whose turn ended and started again is new work too.
    const again = play(wait, [
      [1000, [asking('c')]],
      [1500, [working('a'), asking('c')]],
      [1000 + SETTLE_MS, [working('a'), asking('c')]],
    ]);
    expect(again.wait).toMatchObject({ kind: 'stopped', reason: 'newWork' });
  });

  it('asks again at its limit; a required update installs at its own, whatever runs', () => {
    const normal = play(startWaiting('0.2.0', false, [working('a')], 0), [
      [WAIT_LIMIT_MS - 1, [working('a')]],
      [WAIT_LIMIT_MS, [working('a')]],
    ]);
    expect(normal).toMatchObject({
      installedAt: null,
      wait: { kind: 'stopped', reason: 'timeout', waitedMs: WAIT_LIMIT_MS },
    });
    const required = play(startWaiting('0.2.0', true, [working('a')], 0), [
      [REQUIRED_WAIT_LIMIT_MS - 1, [working('a'), working('n')]],
      [REQUIRED_WAIT_LIMIT_MS, [working('a'), working('n')]],
    ]);
    expect(required.installedAt).toBe(REQUIRED_WAIT_LIMIT_MS);
  });

  it('takes the required limit from when the server began to require the version', () => {
    const wait = startWaiting('0.2.0', false, [working('a')], 0);
    const required = requireNow(wait, 60_000);
    expect(required).toMatchObject({ isRequired: true, deadline: 60_000 + REQUIRED_WAIT_LIMIT_MS });
    expect(requireNow(required, 120_000)).toBe(required);
    const late = requireNow(wait, WAIT_LIMIT_MS - 1000);
    expect(late.deadline).toBe(WAIT_LIMIT_MS);
    expect(minutesLeft(required, 60_000)).toBe(10);
    expect(minutesLeft(required, 60_000 + REQUIRED_WAIT_LIMIT_MS - 1)).toBe(1);
  });

  it('keeps the same wait while nothing changed', () => {
    const wait = startWaiting('0.2.0', false, [working('a')], 0);
    expect(stepWaiting(wait, 1000, [working('a')], nothingQueued).wait).toBe(wait);
    const settling = stepWaiting(wait, 1000, [], nothingQueued).wait as Waiting;
    expect(settling).toMatchObject({ ended: ['a'], settledAt: 1000 });
    expect(stepWaiting(settling, 1500, [], nothingQueued).wait).toBe(settling);
  });
});
