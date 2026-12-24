import { act, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { holdUpdates, PRESSES, pass, pressKey } from '../parts/updateTestKit';
import { PluginPage } from './PluginPage';

afterEach(() => {
  vi.useRealTimers();
});

/** A plugin's page with the keyboard on its 「更新」, where time goes by only as the test says. */
async function showOnUpdate() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const { finish } = holdUpdates(connection);
  const { unmount } = renderWithProviders(<PluginPage />, {
    connection,
    route: '/store/$slug',
    path: '/store/chat-export',
  });
  const title = await screen.findByRole('heading', { level: 1, name: '對話匯出' });
  const head = screen.getByRole('region', { name: '對話匯出' });
  const update = await within(head).findByRole('button', { name: '更新' });
  act(() => update.focus());
  vi.useFakeTimers();
  return {
    unmount,
    title,
    update: () => within(head).getByRole('button', { name: '更新' }),
    ring: () => within(head).getByRole('button', { name: '停止更新「對話匯出」' }),
    finish: async () => {
      finish();
      await pass(150);
      expect(within(head).getByText('已安裝')).toBeInTheDocument();
    },
  };
}

describe('an update asked for on a plugin’s page', () => {
  it('keeps the keyboard on the ring that stops it, then on the page’s title', async () => {
    const { update, ring, title, finish, unmount } = await showOnUpdate();
    await pressKey(update(), 'Enter');
    expect(ring()).toHaveFocus();
    await finish();
    expect(title).toHaveFocus();
    unmount();
  });

  it.each(PRESSES)('goes on when pressed twice in a row by $by', async ({ press }) => {
    const { update, ring, unmount } = await showOnUpdate();
    await press(update());
    await press(ring());
    expect(ring()).toBeInTheDocument();
    unmount();
  });

  it.each(PRESSES)('stops once pressed a moment later by $by, and stays so', async ({ press }) => {
    const { update, ring, unmount } = await showOnUpdate();
    await press(update());
    await pass(600);
    await press(ring());
    await press(update());
    expect(update()).toBeInTheDocument();
    unmount();
  });
});
