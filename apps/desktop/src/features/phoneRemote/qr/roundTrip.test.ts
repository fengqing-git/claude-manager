import { describe, expect, it } from 'vitest';
import { encodeQr, isDark, type QrMatrix } from './encode';
import { formatBits, maskApplies, reservedModules } from './matrix';
import {
  charCountBits,
  dataBlockLengths,
  eccCodewordsPerBlock,
  type Mode,
  totalCodewords,
} from './tables';

const ALPHANUMERIC = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:';

/** The mask the format information names, after checking its BCH code. */
function readMask(matrix: QrMatrix): number {
  let bits = 0;
  const read = (x: number, y: number) => (isDark(matrix, x, y) ? 1 : 0);
  for (let index = 0; index <= 5; index += 1) bits |= read(8, index) << index;
  bits |= read(8, 7) << 6;
  bits |= read(8, 8) << 7;
  bits |= read(7, 8) << 8;
  for (let index = 9; index < 15; index += 1) bits |= read(14 - index, 8) << index;
  const mask = ((bits ^ 0x5412) >>> 10) & 0b111;
  if (formatBits(mask) !== bits) throw new Error('the format information does not check out');
  return mask;
}

/** Codewords in placement order, read the way a scanner does: unmask, then zigzag. */
function readCodewords(matrix: QrMatrix): number[] {
  const { size, version } = matrix;
  const mask = readMask(matrix);
  const reserved = reservedModules(version);
  const total = totalCodewords(version);
  const bits: number[] = [];
  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    const isUpward = ((right + 1) & 2) === 0;
    for (let step = 0; step < size; step += 1) {
      const y = isUpward ? size - 1 - step : step;
      for (const x of [right, right - 1]) {
        if (reserved[y * size + x]) continue;
        bits.push(Number(isDark(matrix, x, y) !== maskApplies(mask, x, y)));
      }
    }
  }
  const codewords: number[] = [];
  for (let index = 0; index < total; index += 1) {
    codewords.push(
      bits.slice(index * 8, index * 8 + 8).reduce((byte, bit) => (byte << 1) | bit, 0),
    );
  }
  return codewords;
}

/** The data codewords in order, undoing the block interleaving. */
function deinterleave(version: number, codewords: readonly number[]): number[] {
  const lengths = dataBlockLengths(version);
  const blocks = lengths.map(() => [] as number[]);
  let next = 0;
  for (let index = 0; index < Math.max(...lengths); index += 1) {
    lengths.forEach((length, block) => {
      if (index < length) blocks[block]?.push(codewords[next++] ?? 0);
    });
  }
  expect(codewords.length - next).toBe(lengths.length * eccCodewordsPerBlock(version));
  return blocks.flat();
}

function decode(matrix: QrMatrix): string {
  const data = deinterleave(matrix.version, readCodewords(matrix));
  const bits = data.flatMap((byte) =>
    Array.from({ length: 8 }, (_, bit) => (byte >>> (7 - bit)) & 1),
  );
  let next = 0;
  const take = (length: number) => {
    let value = 0;
    for (let index = 0; index < length; index += 1) value = (value << 1) | (bits[next++] ?? 0);
    return value;
  };
  const indicator = take(4);
  const mode: Mode = indicator === 0b0010 ? 'alphanumeric' : 'byte';
  if (indicator !== 0b0010 && indicator !== 0b0100) throw new Error('unexpected mode');
  const count = take(charCountBits(mode, matrix.version));
  if (mode === 'byte') {
    return new TextDecoder().decode(Uint8Array.from({ length: count }, () => take(8)));
  }
  let text = '';
  for (let index = 0; index + 1 < count; index += 2) {
    const pair = take(11);
    text += ALPHANUMERIC.charAt(Math.floor(pair / 45)) + ALPHANUMERIC.charAt(pair % 45);
  }
  if (count % 2 === 1) text += ALPHANUMERIC.charAt(take(6));
  return text;
}

function sample(length: number, alphabet: string): string {
  let text = '';
  for (let index = 0; index < length; index += 1) {
    text += alphabet.charAt((index * 13 + 5) % alphabet.length);
  }
  return text;
}

describe('a scanner reading the symbol back', () => {
  const pairing = `CMPAIR1:CMC.MOE:K7Q2-9XZD:${sample(330, 'ABCDEFGHJKLMNPQRSTUVWXYZ234567')}`;
  const cases = [
    'HELLO WORLD',
    'A',
    pairing.replaceAll('-', ''),
    sample(400, 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789:'),
    sample(419, 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789:'),
    'Zoe 的 iPhone: pairing test',
    sample(700, 'abcdefghijklmnopqrstuvwxyz0123456789-_'),
  ];

  it.each(cases.map((text) => [text.length, text] as const))(
    'gets back the %i-character text',
    (_, text) => {
      const matrix = encodeQr(text);
      expect(decode(matrix)).toBe(text);
    },
  );
});
