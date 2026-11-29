export interface DiffLine {
  kind: 'same' | 'add' | 'del';
  text: string;
  /** The line's number on its own side: the new file, or the old one for a removed line. */
  number: number;
}

export interface DiffStats {
  added: number;
  removed: number;
}

/** Past this many cells the middle of the change reads as replaced rather than aligned. */
const MAX_TABLE_CELLS = 250_000;

function splitLines(text: string): string[] {
  if (text === '') return [];
  const lines = text.split('\n');
  if (lines[lines.length - 1] === '') lines.pop();
  return lines;
}

type Step = { kind: DiffLine['kind']; text: string };

function alignMiddle(before: readonly string[], after: readonly string[]): Step[] {
  const replaced: Step[] = [
    ...before.map((text): Step => ({ kind: 'del', text })),
    ...after.map((text): Step => ({ kind: 'add', text })),
  ];
  if (before.length * after.length > MAX_TABLE_CELLS) return replaced;
  const width = after.length + 1;
  const table = new Uint32Array((before.length + 1) * width);
  for (let row = before.length - 1; row >= 0; row -= 1) {
    for (let column = after.length - 1; column >= 0; column -= 1) {
      table[row * width + column] =
        before[row] === after[column]
          ? (table[(row + 1) * width + column + 1] ?? 0) + 1
          : Math.max(table[(row + 1) * width + column] ?? 0, table[row * width + column + 1] ?? 0);
    }
  }
  const steps: Step[] = [];
  let row = 0;
  let column = 0;
  while (row < before.length || column < after.length) {
    if (row < before.length && column < after.length && before[row] === after[column]) {
      steps.push({ kind: 'same', text: before[row] ?? '' });
      row += 1;
      column += 1;
    } else if (
      column >= after.length ||
      (row < before.length &&
        (table[(row + 1) * width + column] ?? 0) >= (table[row * width + column + 1] ?? 0))
    ) {
      steps.push({ kind: 'del', text: before[row] ?? '' });
      row += 1;
    } else {
      steps.push({ kind: 'add', text: after[column] ?? '' });
      column += 1;
    }
  }
  return steps;
}

export function lineDiff(before: string, after: string): DiffLine[] {
  const old = splitLines(before);
  const next = splitLines(after);
  let start = 0;
  while (start < old.length && start < next.length && old[start] === next[start]) start += 1;
  let end = 0;
  while (
    end < old.length - start &&
    end < next.length - start &&
    old[old.length - 1 - end] === next[next.length - 1 - end]
  ) {
    end += 1;
  }
  const steps: Step[] = [
    ...old.slice(0, start).map((text): Step => ({ kind: 'same', text })),
    ...alignMiddle(old.slice(start, old.length - end), next.slice(start, next.length - end)),
    ...old.slice(old.length - end).map((text): Step => ({ kind: 'same', text })),
  ];
  let oldNumber = 0;
  let newNumber = 0;
  return steps.map(({ kind, text }) => {
    if (kind !== 'add') oldNumber += 1;
    if (kind !== 'del') newNumber += 1;
    return { kind, text, number: kind === 'del' ? oldNumber : newNumber };
  });
}

export function diffStats(lines: readonly DiffLine[]): DiffStats {
  let added = 0;
  let removed = 0;
  for (const line of lines) {
    if (line.kind === 'add') added += 1;
    else if (line.kind === 'del') removed += 1;
  }
  return { added, removed };
}
