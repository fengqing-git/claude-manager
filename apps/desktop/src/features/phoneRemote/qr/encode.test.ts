import { describe, expect, it } from 'vitest';
import { encodeQr, isDark, type QrMatrix, qrCodewords, qrPath } from './encode';
import { formatBits, versionBits } from './matrix';
import { fieldMultiply } from './reedSolomon';
import {
  charCountBits,
  dataBlockLengths,
  dataCodewords,
  eccCodewordsPerBlock,
  MAX_VERSION,
  totalCodewords,
} from './tables';

const ALNUM = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789:';

/** A made-up text of `length` characters from `[A-Z0-9:]`. */
function alnum(length: number): string {
  let text = '';
  for (let index = 0; index < length; index += 1)
    text += ALNUM.charAt((index * 7 + 3) % ALNUM.length);
  return text;
}

/** Level M alphanumeric capacity worked out from the data codewords alone. */
function alnumCapacity(version: number): number {
  const bits = dataCodewords(version) * 8 - 4 - charCountBits('alphanumeric', version);
  return Math.floor(bits / 11) * 2 + (bits % 11 >= 6 ? 1 : 0);
}

const FINDER = ['1111111', '1000001', '1011101', '1011101', '1011101', '1000001', '1111111'];

function patternAt(matrix: QrMatrix, left: number, top: number): string[] {
  return FINDER.map((_, row) =>
    Array.from({ length: 7 }, (__, column) =>
      isDark(matrix, left + column, top + row) ? '1' : '0',
    ).join(''),
  );
}

describe('the QR encoder', () => {
  it('uses alphanumeric mode for upper-case text and byte mode for anything else', () => {
    expect((qrCodewords('CMPAIR1:ABC').data[0] ?? 0) >>> 4).toBe(0b0010);
    expect((qrCodewords('cmpair1:abc').data[0] ?? 0) >>> 4).toBe(0b0100);
    expect((qrCodewords('配對').data[0] ?? 0) >>> 4).toBe(0b0100);
  });

  it('matches the standard level M data codeword counts and capacities', () => {
    const data = [16, 28, 44, 64, 86, 108, 124, 154, 182, 216, 254, 290, 334];
    expect(data.map((_, index) => dataCodewords(index + 1))).toEqual(data);
    expect(dataCodewords(20)).toBe(669);
    expect(dataCodewords(40)).toBe(2334);
    const capacities = [20, 38, 61, 90, 122, 154, 178, 221, 262, 311, 366, 419, 483];
    expect(capacities.map((_, index) => alnumCapacity(index + 1))).toEqual(capacities);
    expect(alnumCapacity(40)).toBe(3391);
    for (let version = 1; version <= MAX_VERSION; version += 1) {
      const lengths = dataBlockLengths(version);
      const sum = lengths.reduce((total, length) => total + length, 0);
      expect(sum).toBe(dataCodewords(version));
      expect(sum + lengths.length * eccCodewordsPerBlock(version)).toBe(totalCodewords(version));
    }
  });

  it('picks the smallest version that holds the text', () => {
    const cases: [number, number][] = [
      [1, 1],
      [20, 1],
      [21, 2],
      [311, 10],
      [312, 11],
      [366, 11],
      [367, 12],
      [400, 12],
      [419, 12],
      [420, 13],
      [483, 13],
      [3391, 40],
    ];
    for (const [length, version] of cases) {
      const matrix = encodeQr(alnum(length));
      expect(matrix.version, `${length} characters`).toBe(version);
      expect(matrix.size).toBe(version * 4 + 17);
      expect(matrix.modules).toHaveLength(matrix.size * matrix.size);
    }
  });

  it('refuses text that does not fit version 40', () => {
    expect(() => encodeQr(alnum(3392))).toThrow(RangeError);
    expect(() => encodeQr('a'.repeat(2332))).toThrow(RangeError);
    expect(encodeQr('a'.repeat(2331)).version).toBe(40);
  });

  it('gives the known codewords for HELLO WORLD at 1-M', () => {
    const { version, data, codewords } = qrCodewords('HELLO WORLD');
    expect(version).toBe(1);
    expect(data).toEqual([32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17]);
    expect(codewords.slice(16)).toEqual([196, 35, 39, 119, 235, 215, 231, 226, 93, 23]);
  });

  it('writes error correction every block checks out against', () => {
    for (const text of ['HELLO WORLD', alnum(400), 'x'.repeat(700)]) {
      const { version, codewords } = qrCodewords(text);
      const lengths = dataBlockLengths(version);
      const ecc = eccCodewordsPerBlock(version);
      const longest = Math.max(...lengths);
      const blocks = lengths.map(() => [] as number[]);
      let next = 0;
      for (let index = 0; index < longest; index += 1) {
        lengths.forEach((length, block) => {
          if (index < length) blocks[block]?.push(codewords[next++] ?? -1);
        });
      }
      for (let index = 0; index < ecc; index += 1) {
        for (const block of blocks) block.push(codewords[next++] ?? -1);
      }
      expect(next).toBe(codewords.length);
      for (const block of blocks) {
        let root = 1;
        for (let power = 0; power < ecc; power += 1) {
          const syndrome = block.reduce((sum, value) => fieldMultiply(sum, root) ^ value, 0);
          expect(syndrome).toBe(0);
          root = fieldMultiply(root, 2);
        }
      }
    }
  });

  it('draws the finders, timing, dark module, format and version information', () => {
    for (const text of ['HELLO WORLD', alnum(400)]) {
      const matrix = encodeQr(text);
      const { size } = matrix;
      expect(patternAt(matrix, 0, 0)).toEqual(FINDER);
      expect(patternAt(matrix, size - 7, 0)).toEqual(FINDER);
      expect(patternAt(matrix, 0, size - 7)).toEqual(FINDER);
      for (let index = 8; index < size - 8; index += 1) {
        expect(isDark(matrix, index, 6)).toBe(index % 2 === 0);
        expect(isDark(matrix, 6, index)).toBe(index % 2 === 0);
      }
      expect(isDark(matrix, 8, size - 8)).toBe(true);

      let first = 0;
      let second = 0;
      const read = (x: number, y: number) => (isDark(matrix, x, y) ? 1 : 0);
      for (let index = 0; index <= 5; index += 1) first |= read(8, index) << index;
      first |= read(8, 7) << 6;
      first |= read(8, 8) << 7;
      first |= read(7, 8) << 8;
      for (let index = 9; index < 15; index += 1) first |= read(14 - index, 8) << index;
      for (let index = 0; index < 8; index += 1) second |= read(size - 1 - index, 8) << index;
      for (let index = 8; index < 15; index += 1) second |= read(8, size - 15 + index) << index;
      expect(second).toBe(first);
      const mask = ((first ^ 0x5412) >>> 10) & 0b111;
      expect((first ^ 0x5412) >>> 13).toBe(0b00);
      expect(formatBits(mask)).toBe(first);

      if (matrix.version >= 7) {
        let corner = 0;
        let mirrored = 0;
        for (let index = 0; index < 18; index += 1) {
          corner |= read(size - 11 + (index % 3), Math.floor(index / 3)) << index;
          mirrored |= read(Math.floor(index / 3), size - 11 + (index % 3)) << index;
        }
        expect(corner).toBe(versionBits(matrix.version));
        expect(mirrored).toBe(corner);
      }
    }
    expect(versionBits(7)).toBe(0x07c94);
    expect(formatBits(0)).toBe(0x5412);
  });

  it('is deterministic and treats modules outside the symbol as light', () => {
    const text = alnum(120);
    expect(encodeQr(text)).toEqual(encodeQr(text));
    const matrix = encodeQr(text);
    expect(isDark(matrix, -1, 0)).toBe(false);
    expect(isDark(matrix, 0, matrix.size)).toBe(false);
  });

  it('draws every dark module once in the path, inside the quiet zone', () => {
    const matrix = encodeQr(alnum(400));
    const path = qrPath(matrix);
    let covered = 0;
    for (const match of path.matchAll(/M(\d+) (\d+)h(\d+)v1h-(\d+)z/g)) {
      const [, left = '', top = '', run = ''] = match;
      const x = Number(left) - 4;
      const y = Number(top) - 4;
      for (let offset = 0; offset < Number(run); offset += 1) {
        expect(isDark(matrix, x + offset, y)).toBe(true);
      }
      expect(isDark(matrix, x - 1, y)).toBe(false);
      expect(isDark(matrix, x + Number(run), y)).toBe(false);
      covered += Number(run);
    }
    expect(covered).toBe(matrix.modules.filter(Boolean).length);
    expect(qrPath(matrix, 0).startsWith('M0 0h7')).toBe(true);
  });
});
