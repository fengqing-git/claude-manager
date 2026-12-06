import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { CrewCounts, CrewGoal } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useGoalWords } from './goalWords';

function Line({ goal }: { goal: CrewGoal }) {
  const words = useGoalWords()(goal);
  return <p data-tone={words.tone}>{words.text}</p>;
}

describe('a goal with nothing open left', () => {
  const idle = (patch: Partial<CrewCounts>) =>
    ({
      id: 'o1',
      state: 'idle',
      counts: {
        needsYou: 0,
        working: 0,
        waiting: 0,
        forLead: 0,
        closed: 0,
        landed: 0,
        unlanded: 0,
        unmerged: 0,
        ...patch,
      },
    }) as CrewGoal;

  it('says what was merged and is not in the work branch yet', async () => {
    renderWithProviders(<Line goal={idle({ closed: 4, landed: 1, unlanded: 3 })} />);
    expect(await screen.findByText('3 個做完未驗收')).toHaveAttribute('data-tone', 'quiet');
  });

  it('says its tasks ended, not that their work went in', async () => {
    renderWithProviders(<Line goal={idle({ closed: 2, landed: 1, unmerged: 1 })} />);
    expect(await screen.findByText('任務都結束了')).toBeInTheDocument();
  });
});
