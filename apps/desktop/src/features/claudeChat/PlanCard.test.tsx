import { act, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';
import { PlanCard } from './PlanCard';
import type { ChatEvent, PlanItem } from './protocol';

const TAB = 'tab';

const receive = (...events: ChatEvent[]) =>
  act(() => {
    for (const event of events) useChatStore.getState().receive(TAB, { type: 'event', event });
  });
const plan = (...statuses: PlanItem['status'][]): ChatEvent => ({
  kind: 'plan',
  items: statuses.map((status, index) => ({ content: `Step ${index + 1}`, status })),
});
const start = (turn: string): ChatEvent => ({ kind: 'turn_start', turn });
const end = (turn: string): ChatEvent => ({
  kind: 'turn_end',
  turn,
  reason: 'answer',
  detail: '',
});
const card = () => screen.queryByRole('region', { name: '計畫' });

beforeEach(() => {
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat' } } });
});

describe('PlanCard', () => {
  it('keeps a plan finished in this turn until the turn ends', async () => {
    receive(start('t1'), plan('completed', 'in_progress'));
    renderWithProviders(<PlanCard tabId={TAB} />);
    expect(await screen.findByRole('region', { name: '計畫' })).toBeInTheDocument();
    receive(plan('completed', 'completed'));
    expect(card()).toBeInTheDocument();
    receive(end('t1'));
    expect(card()).not.toBeInTheDocument();
  });

  it('does not bring back a plan an earlier turn finished', async () => {
    receive(start('t1'), plan('completed', 'in_progress'));
    renderWithProviders(<PlanCard tabId={TAB} />);
    expect(await screen.findByRole('region', { name: '計畫' })).toBeInTheDocument();
    receive(plan('completed', 'completed'), end('t1'), start('t2'));
    expect(card()).not.toBeInTheDocument();
    receive(plan('completed', 'completed', 'in_progress'));
    expect(card()).toBeInTheDocument();
  });

  it('keeps showing a plan an earlier turn left unfinished', async () => {
    receive(start('t1'), plan('completed', 'in_progress'), end('t1'), start('t2'));
    renderWithProviders(<PlanCard tabId={TAB} />);
    expect(await screen.findByRole('region', { name: '計畫' })).toBeInTheDocument();
  });
});
