// The standard's penalty score, which picks the mask that is easiest for a camera to read.

const PENALTY_N1 = 3;
const PENALTY_N2 = 3;
const PENALTY_N3 = 40;
const PENALTY_N4 = 10;

/**
 * Runs of one line, newest first, for spotting 1:1:3:1:1 finder look-alikes. The light area
 * outside the symbol counts as part of the first and last runs.
 */
class RunHistory {
  private readonly runs = [0, 0, 0, 0, 0, 0, 0];

  constructor(private readonly size: number) {}

  add(length: number): void {
    const run = this.runs[0] === 0 ? length + this.size : length;
    this.runs.pop();
    this.runs.unshift(run);
  }

  /** Finder look-alikes ending at the current run, with light on at least one side. */
  countPatterns(): number {
    const [before = 0, a = 0, b = 0, c = 0, d = 0, e = 0, after = 0] = this.runs;
    const core = a > 0 && b === a && c === a * 3 && d === a && e === a;
    return (
      (core && before >= a * 4 && after >= a ? 1 : 0) +
      (core && after >= a * 4 && before >= a ? 1 : 0)
    );
  }

  /** Closes the line: a dark run ends, then the light border after it. */
  finish(isDark: boolean, length: number): number {
    let light = length;
    if (isDark) {
      this.add(length);
      light = 0;
    }
    this.add(light + this.size);
    return this.countPatterns();
  }
}

function lineScore(size: number, at: (along: number) => boolean): number {
  let score = 0;
  let isDark = false;
  let length = 0;
  const history = new RunHistory(size);
  for (let along = 0; along < size; along += 1) {
    if (at(along) === isDark) {
      length += 1;
      if (length === 5) score += PENALTY_N1;
      else if (length > 5) score += 1;
    } else {
      history.add(length);
      if (!isDark) score += history.countPatterns() * PENALTY_N3;
      isDark = at(along);
      length = 1;
    }
  }
  return score + history.finish(isDark, length) * PENALTY_N3;
}

/** Lower is better: long runs, 2×2 blocks, finder look-alikes, and an unbalanced dark share. */
export function penaltyScore(modules: readonly boolean[], size: number): number {
  const dark = (x: number, y: number) => modules[y * size + x] === true;
  let score = 0;
  for (let index = 0; index < size; index += 1) {
    score += lineScore(size, (x) => dark(x, index));
    score += lineScore(size, (y) => dark(index, y));
  }
  for (let y = 0; y < size - 1; y += 1) {
    for (let x = 0; x < size - 1; x += 1) {
      const color = dark(x, y);
      if (color === dark(x + 1, y) && color === dark(x, y + 1) && color === dark(x + 1, y + 1)) {
        score += PENALTY_N2;
      }
    }
  }
  const darkCount = modules.reduce((count, isDark) => count + (isDark ? 1 : 0), 0);
  const total = size * size;
  const steps = Math.ceil(Math.abs(darkCount * 20 - total * 10) / total) - 1;
  return score + Math.max(0, steps) * PENALTY_N4;
}
