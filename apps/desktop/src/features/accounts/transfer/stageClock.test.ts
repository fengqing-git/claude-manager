import { describe, expect, it } from 'vitest';
import { StageClock } from './stageClock';

const GB = 1024 ** 3;

/** Reports at four a second for `seconds`, at `perSecond` bytes; returns the last estimate. */
function run(clock: StageClock, stage: string, total: number, perSecond: number, seconds: number) {
  let last: number | null = null;
  for (let tick = 0; tick <= seconds * 4; tick += 1) {
    const at = tick * 250;
    last = clock.update(stage, Math.min(total, (perSecond * at) / 1000), total, at);
  }
  return last;
}

describe('the time left in a stage', () => {
  it('appears only once the pace has held for a few seconds', () => {
    const clock = new StageClock();
    expect(run(clock, 'writing', 18 * GB, 0.5 * GB, 5)).toBeNull();
    const clockLater = new StageClock();
    const left = run(clockLater, 'writing', 18 * GB, 0.5 * GB, 10);
    expect(left).not.toBeNull();
    expect(left).toBeCloseTo(26, 0);
  });

  it('starts over with every stage', () => {
    const clock = new StageClock();
    expect(run(clock, 'linuxCopy', 30 * GB, GB, 12)).not.toBeNull();
    expect(clock.update('linuxCheck', 0, 10 * GB, 13_000)).toBeNull();
    expect(clock.update('linuxCheck', GB, 10 * GB, 14_000)).toBeNull();
  });

  it('stays quiet while the pace changes, then settles', () => {
    const clock = new StageClock();
    let done = 0;
    let last: number | null = 0;
    for (let tick = 0; tick <= 40; tick += 1) {
      done += tick < 20 ? 0.25 * GB : 0.01 * GB;
      last = clock.update('writing', done, 200 * GB, tick * 250);
    }
    expect(last).toBeNull();
    for (let tick = 41; tick <= 400; tick += 1) {
      done += 0.01 * GB;
      last = clock.update('writing', done, 200 * GB, tick * 250);
    }
    expect(last).not.toBeNull();
  });

  it('says nothing for a stage without a size or a pace', () => {
    const clock = new StageClock();
    expect(run(clock, 'finishing', 0, GB, 10)).toBeNull();
    const stalled = new StageClock();
    expect(run(stalled, 'writing', 10 * GB, 0, 10)).toBeNull();
  });
});
