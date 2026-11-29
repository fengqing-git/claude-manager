// Lays codewords out on the symbol: function patterns, the zigzag of data, and the mask.

import { penaltyScore } from './penalty';
import { alignmentPositions, sideLength } from './tables';

/** Level M in the format information. */
const LEVEL_M = 0b00;
const FORMAT_GENERATOR = 0x537;
const FORMAT_XOR = 0x5412;
const VERSION_GENERATOR = 0x1f25;

function bit(value: number, index: number): boolean {
  return ((value >>> index) & 1) === 1;
}

/** The 15 format bits for level M and `mask`: BCH(15, 5), XOR-masked. */
export function formatBits(mask: number): number {
  const data = (LEVEL_M << 3) | mask;
  let remainder = data;
  for (let step = 0; step < 10; step += 1) {
    remainder = (remainder << 1) ^ ((remainder >>> 9) * FORMAT_GENERATOR);
  }
  return ((data << 10) | remainder) ^ FORMAT_XOR;
}

/** The 18 version bits: BCH(18, 6). */
export function versionBits(version: number): number {
  let remainder = version;
  for (let step = 0; step < 12; step += 1) {
    remainder = (remainder << 1) ^ ((remainder >>> 11) * VERSION_GENERATOR);
  }
  return (version << 12) | remainder;
}

/** Whether data mask `mask` inverts the module in column `x`, row `y`. */
export function maskApplies(mask: number, x: number, y: number): boolean {
  switch (mask) {
    case 0:
      return (x + y) % 2 === 0;
    case 1:
      return y % 2 === 0;
    case 2:
      return x % 3 === 0;
    case 3:
      return (x + y) % 3 === 0;
    case 4:
      return (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0;
    case 5:
      return ((x * y) % 2) + ((x * y) % 3) === 0;
    case 6:
      return (((x * y) % 2) + ((x * y) % 3)) % 2 === 0;
    case 7:
      return (((x + y) % 2) + ((x * y) % 3)) % 2 === 0;
    default:
      throw new RangeError(`There is no QR mask ${mask}.`);
  }
}

class Grid {
  readonly size: number;
  readonly modules: boolean[];
  /** Function patterns, which data and masks never touch. */
  readonly reserved: boolean[];

  constructor(readonly version: number) {
    this.size = sideLength(version);
    this.modules = new Array<boolean>(this.size * this.size).fill(false);
    this.reserved = new Array<boolean>(this.size * this.size).fill(false);
    this.drawFunctionPatterns();
  }

  private set(x: number, y: number, isDark: boolean): void {
    const index = y * this.size + x;
    this.modules[index] = isDark;
    this.reserved[index] = true;
  }

  private drawFunctionPatterns(): void {
    const { size } = this;
    for (let index = 0; index < size; index += 1) {
      this.set(6, index, index % 2 === 0);
      this.set(index, 6, index % 2 === 0);
    }
    this.drawFinder(3, 3);
    this.drawFinder(size - 4, 3);
    this.drawFinder(3, size - 4);
    const positions = alignmentPositions(this.version);
    const last = positions.length - 1;
    positions.forEach((y, row) => {
      positions.forEach((x, column) => {
        const isCorner =
          (row === 0 && column === 0) ||
          (row === 0 && column === last) ||
          (row === last && column === 0);
        if (!isCorner) this.drawAlignment(x, y);
      });
    });
    // Reserves the format areas; the chosen mask's bits replace these later.
    this.drawFormat(0);
    this.drawVersion();
  }

  /** The 7×7 finder with its light separator, clipped at the symbol's edge. */
  private drawFinder(centreX: number, centreY: number): void {
    for (let dy = -4; dy <= 4; dy += 1) {
      for (let dx = -4; dx <= 4; dx += 1) {
        const x = centreX + dx;
        const y = centreY + dy;
        if (x < 0 || y < 0 || x >= this.size || y >= this.size) continue;
        const distance = Math.max(Math.abs(dx), Math.abs(dy));
        this.set(x, y, distance !== 2 && distance !== 4);
      }
    }
  }

  private drawAlignment(centreX: number, centreY: number): void {
    for (let dy = -2; dy <= 2; dy += 1) {
      for (let dx = -2; dx <= 2; dx += 1) {
        this.set(centreX + dx, centreY + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
      }
    }
  }

  drawFormat(mask: number): void {
    const bits = formatBits(mask);
    const { size } = this;
    for (let index = 0; index <= 5; index += 1) this.set(8, index, bit(bits, index));
    this.set(8, 7, bit(bits, 6));
    this.set(8, 8, bit(bits, 7));
    this.set(7, 8, bit(bits, 8));
    for (let index = 9; index < 15; index += 1) this.set(14 - index, 8, bit(bits, index));
    for (let index = 0; index < 8; index += 1) this.set(size - 1 - index, 8, bit(bits, index));
    for (let index = 8; index < 15; index += 1) this.set(8, size - 15 + index, bit(bits, index));
    // The module that is always dark.
    this.set(8, size - 8, true);
  }

  private drawVersion(): void {
    if (this.version < 7) return;
    const bits = versionBits(this.version);
    for (let index = 0; index < 18; index += 1) {
      const isDark = bit(bits, index);
      const across = this.size - 11 + (index % 3);
      const down = Math.floor(index / 3);
      this.set(across, down, isDark);
      this.set(down, across, isDark);
    }
  }

  /** Two-column zigzag from the bottom right, skipping the vertical timing column. */
  drawCodewords(codewords: readonly number[]): void {
    const { size } = this;
    const bits = codewords.length * 8;
    let next = 0;
    for (let right = size - 1; right >= 1; right -= 2) {
      if (right === 6) right = 5;
      const isUpward = ((right + 1) & 2) === 0;
      for (let step = 0; step < size; step += 1) {
        const y = isUpward ? size - 1 - step : step;
        for (let offset = 0; offset < 2; offset += 1) {
          const index = y * size + right - offset;
          if (this.reserved[index] || next >= bits) continue;
          this.modules[index] = bit(codewords[next >>> 3] ?? 0, 7 - (next & 7));
          next += 1;
        }
      }
    }
  }

  /** Inverts the data modules `mask` selects; applying it twice undoes it. */
  applyMask(mask: number): void {
    for (let y = 0; y < this.size; y += 1) {
      for (let x = 0; x < this.size; x += 1) {
        const index = y * this.size + x;
        if (!this.reserved[index] && maskApplies(mask, x, y)) {
          this.modules[index] = !this.modules[index];
        }
      }
    }
  }
}

/** Which modules belong to function patterns at `version`. */
export function reservedModules(version: number): readonly boolean[] {
  return new Grid(version).reserved;
}

/** The finished modules, row-major, with the mask of lowest penalty applied. */
export function buildMatrix(version: number, codewords: readonly number[]): boolean[] {
  const grid = new Grid(version);
  grid.drawCodewords(codewords);
  let best = 0;
  let bestScore = Number.POSITIVE_INFINITY;
  for (let mask = 0; mask < 8; mask += 1) {
    grid.applyMask(mask);
    grid.drawFormat(mask);
    const score = penaltyScore(grid.modules, grid.size);
    if (score < bestScore) {
      best = mask;
      bestScore = score;
    }
    grid.applyMask(mask);
  }
  grid.applyMask(best);
  grid.drawFormat(best);
  return grid.modules;
}
