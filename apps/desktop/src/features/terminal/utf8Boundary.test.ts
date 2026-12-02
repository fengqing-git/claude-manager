import { describe, expect, it } from 'vitest';
import { incompleteTailLength } from './utf8Boundary';

const encoder = new TextEncoder();

function tailOf(...bytes: number[]): number {
  return incompleteTailLength(Uint8Array.from(bytes), bytes.length);
}

describe('incompleteTailLength', () => {
  it('is zero where a character ends, whatever its length', () => {
    for (const text of ['', 'a', 'é', '…', '😀', 'a…😀é']) {
      const bytes = encoder.encode(text);
      expect(incompleteTailLength(bytes, bytes.byteLength)).toBe(0);
    }
  });

  it('counts the bytes of a character that stops short', () => {
    expect(tailOf(0x61, 0xc3)).toBe(1);
    expect(tailOf(0x61, 0xe2)).toBe(1);
    expect(tailOf(0x61, 0xe2, 0x80)).toBe(2);
    expect(tailOf(0xf0)).toBe(1);
    expect(tailOf(0xf0, 0x9f)).toBe(2);
    expect(tailOf(0xf0, 0x9f, 0x98)).toBe(3);
  });

  it('agrees with a strict decoder at every cut of a mixed text', () => {
    const bytes = encoder.encode('a…b。「這」é😀\u{feff}\u{10ffff}');
    const strict = new TextDecoder('utf-8', { fatal: true });
    for (let end = 0; end <= bytes.byteLength; end += 1) {
      const whole = end - incompleteTailLength(bytes, end);
      expect(() => strict.decode(bytes.subarray(0, whole))).not.toThrow();
      expect(end - whole).toBeLessThan(4);
    }
  });

  it('holds nothing back for bytes that are not UTF-8', () => {
    expect(tailOf(0x80)).toBe(0);
    expect(tailOf(0x80, 0x80, 0x80, 0x80)).toBe(0);
    expect(tailOf(0xc3, 0xa9, 0xa9)).toBe(0);
    expect(tailOf(0xff)).toBe(0);
    expect(tailOf(0xf8)).toBe(0);
  });

  it('looks no further back than the range it was given', () => {
    const bytes = Uint8Array.from([0xe2, 0x80, 0xa6]);
    expect(incompleteTailLength(bytes, 0)).toBe(0);
    expect(incompleteTailLength(bytes, 1)).toBe(1);
    expect(incompleteTailLength(bytes, 2)).toBe(2);
    expect(incompleteTailLength(bytes, 3)).toBe(0);
  });
});
