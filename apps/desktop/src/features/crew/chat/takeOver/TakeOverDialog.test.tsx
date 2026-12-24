import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { CrewGoal, CrewGoalWaiting } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TakeOverDialog } from './TakeOverDialog';

const LATER = '現在還沒有駕駛員能接手，等有駕駛員能接手時才開始新對話。';

async function ask(waiting: CrewGoalWaiting | undefined) {
  const goal = { id: 'o1', state: 'waiting', ...(waiting ? { waiting } : {}) } as CrewGoal;
  renderWithProviders(<TakeOverDialog goal={goal} isOpen onOpenChange={() => undefined} />);
  return await screen.findByRole('alertdialog');
}

describe('asking for a new conversation of a goal that waits', () => {
  it('says it starts later while no pilot can take it up', async () => {
    expect(await ask({ reason: 'resting' })).toHaveTextContent(LATER);
  });

  it.each<[string, CrewGoalWaiting | undefined]>([
    ['whose pilot could not get ready', { reason: 'claude_not_ready' }],
    ['which the person stopped', undefined],
  ])('says nothing of that for one %s', async (_, waiting) => {
    expect(await ask(waiting)).not.toHaveTextContent(LATER);
  });
});
