import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { DiffView } from './DiffView';
import { inputDiff } from './toolActivity';
import type { PatchHunk } from './toolDetail';
import { patchFileDiff } from './tools/diffModel';

function fileDiff(hunks: PatchHunk[], extra: { isNewFile?: boolean; cutLines?: number } = {}) {
  const diff = patchFileDiff({
    kind: 'patch',
    path: '/w/src/session.rs',
    hunks,
    isNewFile: extra.isNewFile ?? false,
    cutLines: extra.cutLines ?? 0,
  });
  if (!diff) throw new Error('no diff');
  return diff;
}

/** Each body row as its cells' text: `old|new|mark+text`. */
function cells(): string[] {
  const [, body] = screen.getAllByRole('rowgroup');
  return within(body as HTMLElement)
    .getAllByRole('row')
    .map((row) =>
      within(row)
        .getAllByRole('cell')
        .map((cell) => cell.textContent)
        .join('|'),
    );
}

const longHunk = (count: number): PatchHunk => ({
  oldStart: 1,
  oldLines: 0,
  newStart: 1,
  newLines: count,
  lines: Array.from({ length: count }, (_, index) => `+line ${index + 1}`),
});

describe('DiffView', () => {
  it('numbers each line on both sides, keeps its mark, and sets hunks apart', async () => {
    renderWithProviders(
      <DiffView
        layout="row"
        diff={fileDiff([
          { oldStart: 40, oldLines: 2, newStart: 40, newLines: 2, lines: [' a', '-b', '+c'] },
          { oldStart: 90, oldLines: 0, newStart: 90, newLines: 1, lines: ['+y'] },
        ])}
      />,
    );
    // The two number columns are named once, for screen readers.
    const headers = await screen.findAllByRole('columnheader');
    expect(headers.map((header) => header.textContent)).toEqual(['原本的行號', '新的行號']);
    expect(cells()).toEqual(['40|40| a', '41||-b', '|41|+c', '⋯', '|90|+y']);
    expect(screen.getByText('/w/src/session.rs')).toBeInTheDocument();
  });

  it('folds the middle of a long change, and opens it in place', async () => {
    const { user } = renderWithProviders(<DiffView layout="row" diff={fileDiff([longHunk(60)])} />);
    const unfold = await screen.findByRole('button', { name: '展開中間 30 行' });
    expect(screen.getByText('line 20')).toBeInTheDocument();
    expect(screen.queryByText('line 21')).toBeNull();
    expect(screen.queryByText('line 50')).toBeNull();
    expect(screen.getByText('line 51')).toBeInTheDocument();
    await user.click(unfold);
    expect(screen.getByText('line 35')).toBeInTheDocument();
    expect(cells()).toHaveLength(60);
    // The button went away: focus waits in the change, not lost to the page.
    expect(screen.getByText('line 35').closest('[tabindex]')).toHaveFocus();
  });

  it('draws every line in a card, where its frame does the scrolling', async () => {
    renderWithProviders(<DiffView diff={fileDiff([longHunk(60)])} />);
    expect(await screen.findByText('line 35')).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
    expect(screen.getByText('+60')).toBeInTheDocument();
  });

  it('gives a change read from the call’s input no numbers, since its place is unknown', async () => {
    const diff = inputDiff('Edit', { file_path: '/w/a.rs', old_string: 'one', new_string: 'two' });
    if (!diff) throw new Error('no diff');
    renderWithProviders(<DiffView diff={diff} />);
    expect(await screen.findByText('one')).toBeInTheDocument();
    expect(screen.queryByRole('columnheader')).toBeNull();
    expect(screen.getByText('-')).toBeInTheDocument();
    expect(screen.getByText('+')).toBeInTheDocument();
  });

  it('names what a reader would not see where they are asked to let it through', async () => {
    const diff = fileDiff([{ ...longHunk(1), lines: ['+rm\u3164a'] }]);
    const { container, rerender } = renderWithProviders(<DiffView diff={diff} />);
    expect(await screen.findByText('rm\u3164a')).toBeInTheDocument();
    expect(container.querySelector('mark')).toBeNull();
    rerender(<DiffView diff={diff} isGiven />);
    expect(screen.getByText('⟨U+3164⟩').tagName).toBe('MARK');
    expect(cells()).toEqual(['|1|+rm⟨U+3164⟩a']);
  });

  it('says when the file is new and when the plugin left lines out', async () => {
    renderWithProviders(
      <DiffView layout="row" diff={fileDiff([longHunk(3)], { isNewFile: true, cutLines: 5 })} />,
    );
    expect(await screen.findByText('新檔案')).toBeInTheDocument();
    expect(screen.getByText('還有 5 行')).toBeInTheDocument();
  });
});
