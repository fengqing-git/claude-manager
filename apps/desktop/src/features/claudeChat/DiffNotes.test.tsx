import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { type DiffNotes, DiffView } from './DiffView';
import { patchFileDiff } from './tools/diffModel';

const diff = patchFileDiff({
  kind: 'patch',
  path: '/w/src/limit.rs',
  hunks: [{ oldStart: 1, oldLines: 2, newStart: 1, newLines: 2, lines: [' a', '-b', '+c'] }],
  isNewFile: false,
  cutLines: 0,
});

const notes: DiffNotes = {
  label: 'Comment',
  lead: (row) => <button type="button">{`on ${row.text}`}</button>,
  below: (row) => (row.kind === 'del' ? <p>why was b removed</p> : null),
};

describe('a diff with notes on its lines', () => {
  it('leads each line with them, and puts what is said under its line', async () => {
    if (!diff) throw new Error('no diff');
    renderWithProviders(<DiffView diff={diff} isBare notes={notes} />);
    expect(await screen.findByRole('columnheader', { name: 'Comment' })).toBeInTheDocument();
    const [, body] = screen.getAllByRole('rowgroup');
    const rows = within(body as HTMLElement).getAllByRole('row');
    expect(rows).toHaveLength(4);
    expect(within(rows[0] as HTMLElement).getByRole('button', { name: 'on a' })).toBeVisible();
    expect(rows[2]).toHaveTextContent('why was b removed');
    expect(rows[3]).toHaveTextContent('+c');
  });

  it('has no column for them without notes', async () => {
    if (!diff) throw new Error('no diff');
    renderWithProviders(<DiffView diff={diff} />);
    expect(await screen.findAllByRole('columnheader')).toHaveLength(2);
    expect(screen.queryByRole('columnheader', { name: 'Comment' })).toBeNull();
    expect(screen.queryByRole('button', { name: /^on / })).toBeNull();
  });
});
