import { describe, expect, it } from 'vitest';
import { FrameClock } from './frameClock';

function clock() {
  let time = 0;
  const frames = new FrameClock(() => time);
  return { frames, at: (ms: number) => (time = ms) };
}

describe('FrameClock', () => {
  it('times taking a frame in, and tells its paint with the next answer', () => {
    const { frames, at } = clock();
    at(10);
    const first = frames.start();
    at(12.5);
    expect(frames.answer(1, 4, first)).toEqual({ work: 2500, paint: null, paintSerial: null });
    at(20);
    frames.drew();
    at(30);
    const second = frames.start();
    at(31);
    expect(frames.answer(1, 5, second)).toEqual({ work: 1000, paint: 7500, paintSerial: 4 });
  });

  it('says a frame replaced before it was drawn had no paint', () => {
    const { frames, at } = clock();
    frames.answer(1, 1, frames.start());
    at(5);
    expect(frames.answer(1, 2, frames.start())).toMatchObject({ paint: null, paintSerial: 1 });
    at(9);
    frames.drew();
    expect(frames.answer(1, 3, frames.start())).toMatchObject({ paint: 4000, paintSerial: 2 });
  });

  it('keeps each surface apart and counts one draw for all of them', () => {
    const { frames, at } = clock();
    frames.answer(1, 1, frames.start());
    at(2);
    frames.answer(7, 1, frames.start());
    at(10);
    frames.drew();
    at(11);
    expect(frames.answer(1, 2, frames.start()).paint).toBe(10_000);
    expect(frames.answer(7, 2, frames.start()).paint).toBe(8000);
  });

  it('counts a frame drawn before its answer, as a hidden page does, as drawn at once', () => {
    const { frames, at } = clock();
    at(1);
    const started = frames.start();
    at(2);
    frames.drew();
    frames.answer(1, 1, started);
    at(40);
    expect(frames.answer(1, 2, frames.start()).paint).toBe(0);
  });

  it('forgets a closed surface', () => {
    const { frames, at } = clock();
    frames.answer(3, 1, frames.start());
    frames.drew();
    frames.forget(3);
    at(1);
    expect(frames.answer(3, 2, frames.start())).toMatchObject({ paint: null, paintSerial: null });
  });
});
