import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { CrewCounts, CrewGoal, CrewLanding } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { clockText } from '../model/when';
import { useGoalWords } from './goalWords';

const AT = '2026-12-05T10:00:00Z';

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

  it('says when its lead goes on by itself after a turn that failed', async () => {
    const at = new Date();
    renderWithProviders(<Line goal={{ ...idle({ closed: 2 }), goesOnAt: at.toISOString() }} />);
    const words = `剛才出了點問題，${clockText(at.getTime(), Date.now(), 'zh-TW')} 會自己接著做`;
    expect(await screen.findByText(words)).toHaveAttribute('data-tone', 'quiet');
  });

  it.each([
    ['says what blocks its landing', undefined, '合不進去：資料夾有未提交的修改', 'you'],
    ['says nothing of what the person ignored', AT, '任務都結束了', 'quiet'],
  ])('%s', async (_, at, words, tone) => {
    const landing: CrewLanding = {
      state: 'blocked',
      into: 'main',
      ahead: 1,
      problem: 'dirty',
      ...(at ? { dismissed: { problem: 'dirty', at } } : {}),
    };
    renderWithProviders(<Line goal={{ ...idle({ closed: 1 }), landing }} />);
    expect(await screen.findByText(words)).toHaveAttribute('data-tone', tone);
  });
});
