import { describe, expect, it } from 'vitest';
import { isIdle, QUIET_AFTER, readTraffic, type TrafficReading } from './traffic';

const sample = (up: number, down: number) => ({
  instance: 'a',
  up,
  down,
  sent: 0,
  received: 0,
});

describe('traffic readings', () => {
  it('are idle from a quiet start, busy at once, and calm down only after a few quiet seconds', () => {
    let reading: TrafficReading = readTraffic(null, sample(200, 600));
    expect(isIdle(reading)).toBe(true);

    reading = readTraffic(reading, sample(300, 48_000));
    expect(isIdle(reading)).toBe(false);

    // One direction busy is enough.
    reading = readTraffic(reading, sample(1_200, 300));
    expect(isIdle(reading)).toBe(false);

    for (let second = 1; second < QUIET_AFTER; second += 1) {
      reading = readTraffic(reading, sample(100, 400));
      expect(isIdle(reading)).toBe(false);
    }
    reading = readTraffic(reading, sample(100, 400));
    expect(isIdle(reading)).toBe(true);
    expect(reading.sample).toEqual(sample(100, 400));
  });

  it('keeps the last minute for the chart, quiet samples counting as none', () => {
    let reading: TrafficReading = readTraffic(null, sample(300, 48_000));
    reading = readTraffic(reading, sample(100, 400));
    expect(reading.history).toEqual([48_300, 0]);
    for (let index = 0; index < 100; index += 1) reading = readTraffic(reading, sample(0, 5_000));
    expect(reading.history).toHaveLength(60);
    expect(reading.history.at(-1)).toBe(5_000);
  });
});
