import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { SetDeskSight } from '@/ipc/types';
import type { OnScreen } from './sight';
import { SETTLE_MS, SightReporter } from './sightReporter';

const chat = (session: string) => ({ instance: 'work', session });
const showing = (session: string): OnScreen => ({ chats: [chat(session)] });
const sight = (session: string): SetDeskSight => ({
  window: 'main',
  isFront: true,
  chats: [chat(session)],
});
const AWAY: SetDeskSight = { window: 'main' };

function reporting(answer: () => Promise<unknown> = () => Promise.resolve(null)) {
  const told: SetDeskSight[] = [];
  const reporter = new SightReporter('main', (sight) => {
    told.push(sight);
    return answer();
  });
  return { reporter, told };
}

/** Lets a call that was answered end. */
const answered = () => vi.advanceTimersByTimeAsync(0);
const pass = (milliseconds = SETTLE_MS) => vi.advanceTimersByTimeAsync(milliseconds);

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('telling the daemon what is in sight', () => {
  it('waits until it stays the same for a moment', async () => {
    const { reporter, told } = reporting();
    reporter.connected();
    await answered();
    expect(told).toEqual([AWAY]);
    reporter.show(showing('a'));
    await pass(SETTLE_MS - 1);
    reporter.show(showing('b'));
    await pass(SETTLE_MS - 1);
    expect(told).toEqual([AWAY]);
    await pass(1);
    expect(told).toEqual([AWAY, sight('b')]);
  });

  it('says at once that the window is not in front any more', async () => {
    const { reporter, told } = reporting();
    reporter.connected();
    reporter.show(showing('a'));
    await pass();
    reporter.show(showing('b'));
    reporter.show(null);
    expect(told).toEqual([AWAY, sight('a'), AWAY]);
    await pass();
    expect(told).toHaveLength(3);
  });

  it('says nothing twice', async () => {
    const { reporter, told } = reporting();
    reporter.connected();
    reporter.show(showing('a'));
    await pass();
    reporter.show(showing('a'));
    reporter.show(showing('b'));
    reporter.show(showing('a'));
    await pass();
    expect(told).toEqual([AWAY, sight('a')]);
  });

  it('keeps quiet without a connection, and says it anew with every one', async () => {
    const { reporter, told } = reporting();
    reporter.show(showing('a'));
    await pass();
    expect(told).toEqual([]);
    reporter.connected();
    await answered();
    expect(told).toEqual([sight('a')]);
    reporter.disconnected();
    reporter.show(null);
    reporter.show(showing('b'));
    await pass();
    expect(told).toHaveLength(1);
    reporter.connected();
    await answered();
    reporter.connected();
    expect(told).toEqual([sight('a'), sight('b'), sight('b')]);
  });

  it('has one call out at a time, then says how it stands by then', async () => {
    const answers: (() => void)[] = [];
    const { reporter, told } = reporting(
      () => new Promise<void>((resolve) => answers.push(resolve)),
    );
    reporter.connected();
    reporter.show(showing('a'));
    await pass();
    reporter.show(null);
    reporter.show(showing('b'));
    await pass();
    expect(told).toEqual([AWAY]);
    answers[0]?.();
    await answered();
    expect(told).toEqual([AWAY, sight('b')]);
  });

  it('goes on after a call that failed', async () => {
    const { reporter, told } = reporting(() => Promise.reject(new Error('unknown method')));
    reporter.connected();
    await answered();
    reporter.show(showing('a'));
    await pass();
    expect(told).toEqual([AWAY, sight('a')]);
  });
});
