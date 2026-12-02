import { act, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { patchChat, setRunning, showChat } from './chatTestKit';
import { PlanCard } from './PlanCard';
import type { PlanItem } from './protocol';

const TAB = 'tab';

const plan = (...statuses: PlanItem['status'][]) =>
  act(() =>
    patchChat(TAB, {
      plan: statuses.map((status, index) => ({ content: `Step ${index + 1}`, status })),
    }),
  );
const running = (isRunning: boolean) => act(() => setRunning(TAB, isRunning));
const card = () => screen.queryByRole('region', { name: '計畫' });

beforeEach(() => {
  showChat(TAB);
});

describe('PlanCard', () => {
  it('keeps a plan finished in this turn until the turn ends', async () => {
    running(true);
    plan('completed', 'in_progress');
    renderWithProviders(<PlanCard tabId={TAB} />);
    expect(await screen.findByRole('region', { name: '計畫' })).toBeInTheDocument();
    plan('completed', 'completed');
    expect(card()).toBeInTheDocument();
    running(false);
    expect(card()).not.toBeInTheDocument();
  });

  it('keeps showing a plan an earlier turn left unfinished', async () => {
    plan('completed', 'in_progress');
    renderWithProviders(<PlanCard tabId={TAB} />);
    expect(await screen.findByRole('region', { name: '計畫' })).toBeInTheDocument();
  });
});
