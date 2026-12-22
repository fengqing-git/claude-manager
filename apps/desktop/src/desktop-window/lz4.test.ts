import { describe, expect, it } from 'vitest';
import { compressSizePrepended } from './harness/lz4Compress';
import { decompressSizePrepended, Lz4Error } from './lz4';
import { LZ4_FLEX_BLOCKS } from './lz4Fixtures';

function fromBase64(text: string): Uint8Array {
  return Uint8Array.from(atob(text), (character) => character.charCodeAt(0));
}

function fnv1a(bytes: Uint8Array): number {
  let hash = 0x811c9dc5;
  for (const byte of bytes) hash = Math.imul(hash ^ byte, 0x01000193) >>> 0;
  return hash;
}

function random(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let value = state;
    value = Math.imul(value ^ (value >>> 15), value | 1);
    value ^= value + Math.imul(value ^ (value >>> 7), value | 61);
    return ((value ^ (value >>> 14)) >>> 0) / 4_294_967_296;
  };
}

function decode(block: Uint8Array, expected: number): Uint8Array {
  const output = new Uint8Array(expected);
  decompressSizePrepended(block, expected, output);
  return output;
}

/** A block with the size prefix of `size` and the raw LZ4 bytes after it. */
function block(size: number, ...bytes: number[]): Uint8Array {
  return Uint8Array.from([
    size & 0xff,
    (size >>> 8) & 0xff,
    (size >>> 16) & 0xff,
    size >>> 24,
    ...bytes,
  ]);
}

// Megabytes are packed, unpacked and compared: over 5 s on a busy machine.
describe('decompressSizePrepended', { timeout: 20_000 }, () => {
  it.each(LZ4_FLEX_BLOCKS)('decodes what lz4_flex packs: $name', (fixture) => {
    const pixels = decode(fromBase64(fixture.block), fixture.width * fixture.height * 4);
    expect(fnv1a(pixels)).toBe(fixture.fnv1a);
  });

  it('decodes the gradient lz4_flex packs byte for byte', () => {
    const fixture = LZ4_FLEX_BLOCKS.find(({ name }) => name === 'gradient16x8');
    if (!fixture) throw new Error('missing fixture');
    const expected = Uint8Array.from({ length: 16 * 8 * 4 }, (_, index) => index % 251);
    expect(decode(fromBase64(fixture.block), expected.length)).toEqual(expected);
  });

  it('round-trips solid, patterned, random and mixed pixels of many sizes', () => {
    const next = random(7);
    const sizes = [
      0, 1, 4, 5, 12, 13, 15, 16, 17, 31, 32, 33, 255, 256, 270, 1024, 4099, 65_536, 200_003,
    ];
    for (const size of sizes) {
      const inputs = [
        new Uint8Array(size).fill(0x5a),
        Uint8Array.from({ length: size }, (_, index) => index % 4),
        Uint8Array.from({ length: size }, (_, index) => (index * 31) % 7),
        Uint8Array.from({ length: size }, () => Math.floor(next() * 256)),
        Uint8Array.from({ length: size }, (_, index) =>
          (index >> 9) % 2 ? Math.floor(next() * 4) : 200,
        ),
      ];
      for (const input of inputs) {
        expect(decode(compressSizePrepended(input), size)).toEqual(input);
      }
    }
  });

  it('copies long overlapping matches of every short period', () => {
    for (let period = 1; period <= 40; period++) {
      const input = Uint8Array.from({ length: 5000 }, (_, index) => (index % period) * 3);
      expect(decode(compressSizePrepended(input), input.length)).toEqual(input);
    }
  });

  it('handles literal and match lengths at the 15 and 255 boundaries', () => {
    // 15 literals take an extension byte of 0; 15 + 255 take 255 then 0.
    for (const literals of [14, 15, 16, 269, 270, 271, 525]) {
      const bytes = Array.from({ length: literals }, (_, index) => index & 0xff);
      const extension =
        literals >= 15
          ? [...Array(Math.floor((literals - 15) / 255)).fill(255), (literals - 15) % 255]
          : [];
      const encoded = block(literals, (Math.min(literals, 15) << 4) | 0, ...extension, ...bytes);
      expect(Array.from(decode(encoded, literals))).toEqual(bytes);
    }
    // One literal, then a match of 4 + 15 + 255 + 1 at offset 1.
    const encoded = block(1 + 275, 0x1f, 9, 1, 0, 255, 1, 0x00);
    expect(Array.from(decode(encoded, 276))).toEqual(Array(276).fill(9));
  });

  it('refuses a block that claims a size other than its rectangle', () => {
    const encoded = compressSizePrepended(new Uint8Array(64));
    expect(() => decode(encoded, 68)).toThrow(Lz4Error);
    expect(() => decode(encoded, 60)).toThrow(Lz4Error);
    expect(() => decompressSizePrepended(encoded, 64, new Uint8Array(64))).not.toThrow();
  });

  it('refuses a size prefix the rectangle cannot hold, before reading on', () => {
    const encoded = block(0xffff_fff0, 0x10, 1);
    expect(() => decode(encoded, 4)).toThrow(/claims 4294967280 bytes/);
  });

  it('refuses blocks shorter than the size prefix', () => {
    for (const length of [0, 1, 2, 3]) {
      expect(() => decode(new Uint8Array(length), 0)).toThrow(Lz4Error);
    }
  });

  it('refuses an empty body', () => {
    expect(() => decode(block(4), 4)).toThrow(/before its last sequence/);
  });

  it('refuses literals that run past the block', () => {
    expect(() => decode(block(4, 0x40, 1, 2, 3), 4)).toThrow(/run past the block/);
    expect(() => decode(block(20, 0xf0), 20)).toThrow(/literal length runs past/);
    expect(() => decode(block(300, 0xf0, 255), 300)).toThrow(/literal length runs past/);
  });

  it('refuses literals that would overflow the output', () => {
    expect(() => decode(block(4, 0x50, 1, 2, 3, 4, 5), 4)).toThrow(/overflow the output/);
    // A long run of 255s is refused as soon as it passes the output, not at its end.
    const run = Array(10_000).fill(255);
    expect(() => decode(block(8, 0xf0, ...run), 8)).toThrow(/overflow the output/);
  });

  it('refuses a match offset that is missing, zero or before the output', () => {
    expect(() => decode(block(8, 0x10, 1, 0), 8)).toThrow(/offset runs past/);
    expect(() => decode(block(8, 0x10, 1, 0, 0), 8)).toThrow(/offset outside/);
    expect(() => decode(block(8, 0x10, 1, 2, 0), 8)).toThrow(/offset outside/);
  });

  it('refuses a match that would overflow the output', () => {
    expect(() => decode(block(6, 0x14, 1, 1, 0), 6)).toThrow(/match overflows/);
    expect(() => decode(block(6, 0x1f, 1, 1, 0), 6)).toThrow(/match length runs past|overflows/);
    expect(() => decode(block(30, 0x1f, 1, 1, 0, 255, 255), 30)).toThrow(/match overflows/);
  });

  it('refuses a block that stops short of its size', () => {
    expect(() => decode(block(8, 0x40, 1, 2, 3, 4), 8)).toThrow(/holds 4 bytes, not 8/);
    expect(() => decode(block(9, 0x10, 1, 1, 0, 0x10, 2), 9)).toThrow(/holds 6 bytes/);
  });

  it('refuses an output buffer smaller than the rectangle', () => {
    const encoded = compressSizePrepended(new Uint8Array(16));
    expect(() => decompressSizePrepended(encoded, 16, new Uint8Array(15))).toThrow(RangeError);
  });

  it('never writes past the rectangle or throws anything but Lz4Error on mutated blocks', () => {
    const next = random(99);
    const blocks = [
      compressSizePrepended(
        Uint8Array.from({ length: 4096 }, (_, index) => ((index >> 6) % 3) * 40),
      ),
      compressSizePrepended(Uint8Array.from({ length: 4096 }, () => Math.floor(next() * 16))),
      ...LZ4_FLEX_BLOCKS.map((fixture) => fromBase64(fixture.block)),
    ];
    const guard = 64;
    for (const valid of blocks) {
      const expected =
        (valid[0] as number) | ((valid[1] as number) << 8) | ((valid[2] as number) << 16);
      for (let trial = 0; trial < 1500; trial++) {
        const mutated = valid.slice(
          0,
          trial % 7 === 0 ? Math.floor(next() * valid.length) : valid.length,
        );
        for (let flips = 1 + Math.floor(next() * 3); flips > 0 && mutated.length > 4; flips--) {
          const at = 4 + Math.floor(next() * (mutated.length - 4));
          mutated[at] = Math.floor(next() * 256);
        }
        const output = new Uint8Array(expected + guard).fill(0xee);
        try {
          decompressSizePrepended(mutated, expected, output);
        } catch (error) {
          expect(error).toBeInstanceOf(Lz4Error);
        }
        expect(output.subarray(expected).every((byte) => byte === 0xee)).toBe(true);
      }
    }
  });
});
