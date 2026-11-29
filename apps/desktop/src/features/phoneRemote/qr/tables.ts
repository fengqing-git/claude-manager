// Version tables and layout arithmetic for QR codes at error correction level M only.

export const MAX_VERSION = 40;

/** Level M error correction codewords per block, by version (index 0 unused). */
const ECC_PER_BLOCK: readonly number[] = [
  -1, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28,
  28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28,
];

/** Level M error correction blocks, by version (index 0 unused). */
const BLOCKS: readonly number[] = [
  -1, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25,
  26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49,
];

export type Mode = 'alphanumeric' | 'byte';

function entry(table: readonly number[], version: number): number {
  const value = table[version];
  if (value === undefined || value < 0) throw new RangeError(`There is no QR version ${version}.`);
  return value;
}

export function sideLength(version: number): number {
  return version * 4 + 17;
}

/** Modules left for data and error correction once every function pattern is drawn. */
export function rawDataModules(version: number): number {
  let result = (16 * version + 128) * version + 64;
  if (version >= 2) {
    const alignments = Math.floor(version / 7) + 2;
    result -= (25 * alignments - 10) * alignments - 55;
    if (version >= 7) result -= 36;
  }
  return result;
}

export function totalCodewords(version: number): number {
  return Math.floor(rawDataModules(version) / 8);
}

export function eccCodewordsPerBlock(version: number): number {
  return entry(ECC_PER_BLOCK, version);
}

export function blockCount(version: number): number {
  return entry(BLOCKS, version);
}

export function dataCodewords(version: number): number {
  return totalCodewords(version) - eccCodewordsPerBlock(version) * blockCount(version);
}

/** Data codewords in each block: the short blocks first, then those one longer. */
export function dataBlockLengths(version: number): number[] {
  const blocks = blockCount(version);
  const total = totalCodewords(version);
  const shortBlocks = blocks - (total % blocks);
  const shortData = Math.floor(total / blocks) - eccCodewordsPerBlock(version);
  return Array.from({ length: blocks }, (_, block) => shortData + (block < shortBlocks ? 0 : 1));
}

/** Centre coordinates of the alignment patterns along each axis. */
export function alignmentPositions(version: number): number[] {
  if (version === 1) return [];
  const count = Math.floor(version / 7) + 2;
  const step = version === 32 ? 26 : Math.ceil((version * 4 + 4) / (count * 2 - 2)) * 2;
  const result = [6];
  for (let position = sideLength(version) - 7; result.length < count; position -= step) {
    result.splice(1, 0, position);
  }
  return result;
}

export function charCountBits(mode: Mode, version: number): number {
  if (mode === 'alphanumeric') return version < 10 ? 9 : version < 27 ? 11 : 13;
  return version < 10 ? 8 : 16;
}
