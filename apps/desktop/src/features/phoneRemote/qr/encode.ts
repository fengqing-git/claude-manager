// A QR code encoder for level M (ISO/IEC 18004): one alphanumeric or byte segment.

import { buildMatrix } from './matrix';
import { eccRemainder, generatorPolynomial } from './reedSolomon';
import {
  charCountBits,
  dataBlockLengths,
  dataCodewords,
  eccCodewordsPerBlock,
  MAX_VERSION,
  type Mode,
  sideLength,
} from './tables';

export interface QrMatrix {
  /** Modules per side, without the quiet zone. */
  readonly size: number;
  readonly version: number;
  /** Row-major, `size * size`; true is a dark module. */
  readonly modules: readonly boolean[];
}

const ALPHANUMERIC = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:';
const ALPHANUMERIC_TEXT = /^[0-9A-Z $%*+\-./:]*$/;
const MODE_INDICATOR: Record<Mode, number> = { alphanumeric: 0b0010, byte: 0b0100 };
const PAD_BYTES = [0xec, 0x11] as const;

interface Segment {
  mode: Mode;
  /** Characters for alphanumeric, bytes for byte mode. */
  count: number;
  bits: number[];
}

function append(bits: number[], value: number, length: number): void {
  for (let index = length - 1; index >= 0; index -= 1) bits.push((value >>> index) & 1);
}

function alphanumericValue(character: string): number {
  return ALPHANUMERIC.indexOf(character);
}

function segmentOf(text: string): Segment {
  const bits: number[] = [];
  if (ALPHANUMERIC_TEXT.test(text)) {
    let index = 0;
    for (; index + 1 < text.length; index += 2) {
      const pair =
        alphanumericValue(text.charAt(index)) * 45 + alphanumericValue(text.charAt(index + 1));
      append(bits, pair, 11);
    }
    if (index < text.length) append(bits, alphanumericValue(text.charAt(index)), 6);
    return { mode: 'alphanumeric', count: text.length, bits };
  }
  const bytes = new TextEncoder().encode(text);
  for (const value of bytes) append(bits, value, 8);
  return { mode: 'byte', count: bytes.length, bits };
}

function bitsAt(segment: Segment, version: number): number | null {
  const countBits = charCountBits(segment.mode, version);
  if (segment.count >= 2 ** countBits) return null;
  return 4 + countBits + segment.bits.length;
}

function smallestVersion(segment: Segment): number {
  for (let version = 1; version <= MAX_VERSION; version += 1) {
    const needed = bitsAt(segment, version);
    if (needed !== null && needed <= dataCodewords(version) * 8) return version;
  }
  throw new RangeError('The text is too long for a QR code.');
}

/** Mode, count, data, terminator, and padding, as bytes. */
function dataBytes(segment: Segment, version: number): number[] {
  const capacity = dataCodewords(version) * 8;
  const bits: number[] = [];
  append(bits, MODE_INDICATOR[segment.mode], 4);
  append(bits, segment.count, charCountBits(segment.mode, version));
  bits.push(...segment.bits);
  append(bits, 0, Math.min(4, capacity - bits.length));
  append(bits, 0, (8 - (bits.length % 8)) % 8);
  const bytes: number[] = [];
  for (let index = 0; index < bits.length; index += 8) {
    bytes.push(bits.slice(index, index + 8).reduce((byte, value) => (byte << 1) | value, 0));
  }
  for (let pad = 0; bytes.length < capacity / 8; pad += 1) bytes.push(PAD_BYTES[pad % 2] ?? 0);
  return bytes;
}

/** Splits the data into blocks, adds each block's error correction, and interleaves them. */
function interleave(version: number, data: readonly number[]): number[] {
  const generator = generatorPolynomial(eccCodewordsPerBlock(version));
  const dataBlocks: number[][] = [];
  let offset = 0;
  for (const length of dataBlockLengths(version)) {
    dataBlocks.push(data.slice(offset, offset + length));
    offset += length;
  }
  const eccBlocks = dataBlocks.map((block) => eccRemainder(block, generator));
  const longest = Math.max(...dataBlocks.map((block) => block.length));
  const result: number[] = [];
  for (let index = 0; index < longest; index += 1) {
    for (const block of dataBlocks) {
      const value = block[index];
      if (value !== undefined) result.push(value);
    }
  }
  for (let index = 0; index < generator.length; index += 1) {
    for (const block of eccBlocks) result.push(block[index] ?? 0);
  }
  return result;
}

/** The version, the data codewords before error correction, and the final codeword sequence. */
export function qrCodewords(text: string): {
  version: number;
  data: number[];
  codewords: number[];
} {
  const segment = segmentOf(text);
  const version = smallestVersion(segment);
  const data = dataBytes(segment, version);
  return { version, data, codewords: interleave(version, data) };
}

/**
 * Level M, the smallest version that fits; alphanumeric mode when every character is in that
 * set (0-9 A-Z space $ % * + - . / :), byte mode (UTF-8) otherwise. Throws RangeError when the
 * text does not fit version 40.
 */
export function encodeQr(text: string): QrMatrix {
  const { version, codewords } = qrCodewords(text);
  return { size: sideLength(version), version, modules: buildMatrix(version, codewords) };
}

export function isDark(matrix: QrMatrix, x: number, y: number): boolean {
  if (x < 0 || y < 0 || x >= matrix.size || y >= matrix.size) return false;
  return matrix.modules[y * matrix.size + x] === true;
}

/**
 * SVG path data for the dark modules, one unit per module, offset by `quietZone` modules;
 * horizontal runs merged so the path stays short.
 */
export function qrPath(matrix: QrMatrix, quietZone = 4): string {
  const parts: string[] = [];
  for (let y = 0; y < matrix.size; y += 1) {
    let x = 0;
    while (x < matrix.size) {
      if (!isDark(matrix, x, y)) {
        x += 1;
        continue;
      }
      let end = x;
      while (isDark(matrix, end, y)) end += 1;
      const run = end - x;
      parts.push(`M${x + quietZone} ${y + quietZone}h${run}v1h-${run}z`);
      x = end;
    }
  }
  return parts.join('');
}
