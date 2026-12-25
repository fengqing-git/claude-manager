import { describe, expect, it } from 'vitest';
import type { ToolChild } from '../chatModel';
import type { PatchHunk, ToolDetail } from '../toolDetail';
import { type DiffEntry, foldDiff, patchFileDiff, toolFileDiff } from './diffModel';

function patch(hunks: PatchHunk[], extra: Partial<Extract<ToolDetail, { kind: 'patch' }>> = {}) {
  return {
    kind: 'patch' as const,
    path: '/w/src/a.rs',
    hunks,
    isNewFile: false,
    cutLines: 0,
    ...extra,
  };
}

/** `old/new mark text`, `-` for a missing number, `~` for the gap between hunks. */
function rows(entries: readonly DiffEntry[]): string[] {
  return entries.map((entry) =>
    entry.kind === 'break'
      ? '~'
      : `${entry.oldNumber ?? '-'}/${entry.newNumber ?? '-'} ${entry.kind} ${entry.text}`,
  );
}

function edit(overrides: Partial<ToolChild> = {}): ToolChild {
  return {
    id: 'e',
    tool: 'Edit',
    input: { file_path: '/w/src/a.rs', old_string: 'b', new_string: 'c' },
    state: 'done',
    output: '',
    ...overrides,
  };
}

describe('a change drawn from the CLI’s patch', () => {
  it('numbers both sides, and the second hunk from where it starts', () => {
    const diff = patchFileDiff(
      patch([
        { oldStart: 40, oldLines: 3, newStart: 40, newLines: 3, lines: [' a', '-b', '+c', ' d'] },
        { oldStart: 90, oldLines: 1, newStart: 90, newLines: 2, lines: [' x', '+y'] },
      ]),
    );
    expect(diff && rows(diff.entries)).toEqual([
      '40/40 same a',
      '41/- del b',
      '-/41 add c',
      '42/42 same d',
      '~',
      '90/90 same x',
      '-/91 add y',
    ]);
    expect(diff?.stats).toEqual({ added: 2, removed: 1 });
    expect(diff?.hasNumbers).toBe(true);
  });

  it('keeps the patch’s own remarks without a number', () => {
    const diff = patchFileDiff(
      patch([
        {
          oldStart: 1,
          oldLines: 1,
          newStart: 1,
          newLines: 1,
          lines: ['-a', '\\ No newline at end of file', '+a'],
        },
      ]),
    );
    expect(diff && rows(diff.entries)).toEqual([
      '1/- del a',
      '-/- note \\ No newline at end of file',
      '-/1 add a',
    ]);
  });

  it('numbers a new file from line one when the CLI gives no hunks for it', () => {
    const diff = patchFileDiff(patch([], { isNewFile: true }), { content: 'one\ntwo\n' });
    expect(diff && rows(diff.entries)).toEqual(['-/1 add one', '-/2 add two']);
    expect(diff?.isNewFile).toBe(true);
    expect(patchFileDiff(patch([]), { content: 'x' })).toBeNull();
  });
});

describe('the change of a call', () => {
  it('reads what the call asked for, without numbers, until the patch is back', () => {
    const asked = toolFileDiff(edit({ state: 'running' }));
    expect(asked?.hasNumbers).toBe(false);
    expect(asked && rows(asked.entries)).toEqual(['-/- del b', '-/- add c']);
    const made = toolFileDiff(
      edit({
        detail: patch([
          { oldStart: 7, oldLines: 1, newStart: 7, newLines: 1, lines: ['-b', '+c'] },
        ]),
      }),
    );
    expect(made && rows(made.entries)).toEqual(['7/- del b', '-/7 add c']);
    expect(toolFileDiff(edit({ tool: 'Bash', input: { command: 'ls' } }))).toBeNull();
  });

  it('is of each place in the file until the patch has them all', () => {
    const input = { file_path: '/w/src/a.rs', old_string: 'b', new_string: 'c', replace_all: true };
    expect(toolFileDiff(edit({ input }))).toMatchObject({ isEverywhere: true, stats: null });
    const places = [7, 90].map((at) => ({
      oldStart: at,
      oldLines: 1,
      newStart: at,
      newLines: 1,
      lines: ['-b', '+c'],
    }));
    const made = toolFileDiff(edit({ input, detail: patch(places) }));
    expect(made).toMatchObject({ isEverywhere: false, stats: { added: 2, removed: 2 } });
    expect(made && rows(made.entries)).toEqual([
      '7/- del b',
      '-/7 add c',
      '~',
      '90/- del b',
      '-/90 add c',
    ]);
  });
});

describe('folding a long change', () => {
  const lines = (count: number): DiffEntry[] =>
    Array.from({ length: count }, (_, index) => ({
      kind: 'add' as const,
      text: `line ${index + 1}`,
      oldNumber: null,
      newNumber: index + 1,
    }));

  it('leaves 40 lines whole', () => {
    expect(foldDiff(lines(40))).toBeNull();
  });

  it('shows the first 20 and the last 10 of more', () => {
    const fold = foldDiff(lines(60));
    expect(fold?.hidden).toBe(30);
    expect(fold?.head.map((entry) => (entry.kind === 'add' ? entry.newNumber : 0))).toEqual(
      Array.from({ length: 20 }, (_, index) => index + 1),
    );
    expect(fold?.tail.map((entry) => (entry.kind === 'add' ? entry.newNumber : 0))).toEqual(
      Array.from({ length: 10 }, (_, index) => index + 51),
    );
  });

  it('counts lines, not the gaps between hunks', () => {
    const entries: DiffEntry[] = [...lines(25), { kind: 'break' }, ...lines(25)];
    const fold = foldDiff(entries);
    expect(fold?.hidden).toBe(20);
    expect(fold?.head).toHaveLength(20);
    expect(fold?.tail).toHaveLength(10);
  });
});
