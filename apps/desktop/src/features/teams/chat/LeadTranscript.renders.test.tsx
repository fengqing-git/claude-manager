import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { goalIds } from '@/ipc/mock/teams/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TeamsPage } from '../TeamsPage';
import { teamsMock } from '../teamsTestKit';

/** How many times each of the 對話 rows of its own was drawn, by row. */
const drawn = vi.hoisted(() => new Map<string, number>());
const count = (id: string) => drawn.set(id, (drawn.get(id) ?? 0) + 1);
vi.mock('./TalkRows', async (original) => {
  const real = await original<typeof import('./TalkRows')>();
  return {
    ...real,
    OwnerBubble: (props: Parameters<typeof real.OwnerBubble>[0]) => {
      count(props.item.id);
      return real.OwnerBubble(props);
    },
    SayHead: (props: Parameters<typeof real.SayHead>[0]) => {
      count(props.head.id);
      return real.SayHead(props);
    },
  };
});

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

describe('監工’s conversation while it streams', () => {
  it('draws again only the rows the answer goes into, not those above it', async () => {
    const { connection } = teamsMock();
    dispose = connection.dispose;
    const { user } = renderWithProviders(<TeamsPage />, {
      path: `/team?goal=${goalIds.scroll}`,
      route: '/team',
      connection,
    });
    await screen.findByText(/先讓程式設計改成兩張畫面同時傳/);
    const before = new Map(drawn);
    // The person's words and the head of 監工's answer to them.
    expect(before.size).toBeGreaterThanOrEqual(2);

    const box = screen.getByRole('textbox', { name: '跟監工說話' });
    await user.type(box, '順便看一下 Windows{Enter}');
    await screen.findByText(/收到「順便看一下 Windows」/, {}, { timeout: 6000 });
    const reply = await screen.findByText(/直接問你/, {}, { timeout: 8000 });
    // The answer came in ten pieces and more (six characters each)…
    expect([...(reply.textContent ?? '')].length).toBeGreaterThan(54);
    // …while each row above it was drawn again only as the turn started and ended.
    const again = Object.fromEntries(
      [...before].map(([id, times]) => [id, (drawn.get(id) ?? 0) - times]),
    );
    for (const times of Object.values(again)) expect(times).toBeLessThanOrEqual(2);
  }, 20000);
});
