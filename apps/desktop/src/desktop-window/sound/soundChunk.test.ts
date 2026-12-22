import { describe, expect, it } from 'vitest';
import { encodeSound } from '../harness/soundEncoder';
import { readSound, soundEnd } from './soundChunk';

const samples = Int16Array.of(1, -1, 32_767, -32_768);

describe('readSound', () => {
  it('reads where sound belongs and its samples, left and right in turn', () => {
    const sound = readSound(encodeSound(960, samples));
    expect(sound).toEqual({ position: 960, samples });
    expect(sound && soundEnd(sound)).toBe(962);
  });

  it('counts on for longer than any computer runs', () => {
    const position = 2 ** 53 - 1_000;
    expect(readSound(encodeSound(position, samples))?.position).toBe(position);
  });

  it('takes 100 ms at most', () => {
    expect(readSound(encodeSound(0, new Int16Array(9_600)))?.samples).toHaveLength(9_600);
    expect(readSound(encodeSound(0, new Int16Array(9_602)))).toBeNull();
  });

  it.each([
    ['nothing at all', new ArrayBuffer(0)],
    ['a position alone', new ArrayBuffer(8)],
    ['half a position', new ArrayBuffer(4)],
    ['half a frame', new ArrayBuffer(10)],
    ['a frame and a half', new ArrayBuffer(14)],
    ['a position past what can be counted', encodeSound(2 ** 53, samples)],
    ['a view of a buffer', new Uint8Array(12)],
    ['text', 'sound'],
    ['a control message', { type: 'sound', audible: true, muted: false }],
    ['nothing', null],
  ])('refuses %s', (_, message) => {
    expect(readSound(message)).toBeNull();
  });
});
