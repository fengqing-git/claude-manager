import { screen, within } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it } from 'vitest';
import type { CrewTaskResult } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ResultChips } from './ResultChips';
import type { ResultCounts } from './results';

function Chips({ counts }: { counts: ResultCounts }) {
  const [value, setValue] = useState<CrewTaskResult | null>(null);
  return (
    <>
      <ResultChips counts={counts} value={value} onChange={setValue} />
      <output>{value ?? 'all'}</output>
    </>
  );
}

describe('the results of the closed group', () => {
  it('says each in its own place and picks one at a time, or none', async () => {
    const { user } = renderWithProviders(
      <Chips counts={{ landed: 1203, unlanded: 42, unmerged: 0 }} />,
    );
    const group = await screen.findByRole('radiogroup', { name: '依結果篩選' });
    const chips = within(group).getAllByRole('radio');
    expect(chips.map((chip) => chip.getAttribute('aria-label'))).toEqual([
      '已合入工作分支，1,203 個任務',
      '做完未驗收，42 個任務',
      '關閉未合入，0 個任務',
    ]);
    expect(chips.map((chip) => chip.textContent)).toEqual([
      '已合入工作分支1,203',
      '做完未驗收42',
      '關閉未合入0',
    ]);
    // None of it here: it keeps its place and cannot be picked.
    expect(chips[2]).toBeDisabled();

    await user.click(chips[1] as HTMLElement);
    expect(chips[1]).toBeChecked();
    expect(screen.getByRole('status')).toHaveTextContent('unlanded');
    await user.click(chips[0] as HTMLElement);
    expect(chips[0]).toBeChecked();
    expect(chips[1]).not.toBeChecked();
    // Again: every closed one.
    await user.click(chips[0] as HTMLElement);
    expect(chips[0]).not.toBeChecked();
    expect(screen.getByRole('status')).toHaveTextContent('all');
  });
});
