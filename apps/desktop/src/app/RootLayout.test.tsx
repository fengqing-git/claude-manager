import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AppLayout } from './AppLayout';
import { RootLayout } from './RootLayout';

const STRIP = /這是「Ada」的電腦/;

function show(linked = mockLinkedWindow('Ada'), connection?: MockConnection) {
  return renderWithProviders(
    <LinkedWindowProvider value={linked}>
      <RootLayout />
    </LinkedWindowProvider>,
    { connection },
  );
}

describe('a linked window', () => {
  it('has the strip that names the computer above every page', async () => {
    pretendPlatform('mac');
    const view = show();
    await screen.findByRole('region', { name: STRIP });
    const root = document.documentElement;
    expect(root).toHaveAttribute('data-linked');
    view.unmount();
  });

  it('takes this computer’s look and language before the other one answers', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    // It says nothing at all: it is slow, or silent on purpose.
    connection.client.call = vi.fn(() => new Promise<never>(() => {}));
    connection.client.subscribe = () => () => {};
    const linked = { ...mockLinkedWindow('Ada'), appearance: 'dark', language: 'ja' } as const;
    const view = show(linked, connection);
    await waitFor(() => expect(document.documentElement).toHaveAttribute('lang', 'ja-JP'));
    expect(document.documentElement.dataset.theme).toBe('dark');
    view.unmount();
  });

  it('has Windows’ buttons in the strip, and no second set', async () => {
    pretendPlatform('windows');
    const view = show();
    const strip = await screen.findByRole('region', { name: STRIP });
    expect(within(strip).getByRole('button', { name: '最小化' })).toBeVisible();
    expect(screen.getAllByRole('button', { name: '最小化' })).toHaveLength(1);
    view.unmount();
  });

  it('keeps the Mac’s window buttons in the strip alone, and the app’s name in the sidebar', async () => {
    pretendPlatform('mac');
    const view = renderWithProviders(
      <LinkedWindowProvider value={mockLinkedWindow('Ada')}>
        <AppLayout />
      </LinkedWindowProvider>,
      { path: '/accounts' },
    );
    await screen.findByRole('navigation', { name: '側邊欄' });
    expect(view.container.querySelector('[class*="lights"]')).toBeNull();
    expect(view.container.querySelector('[class*="appTitle"]')).toHaveTextContent('Claude Manager');
    view.unmount();
  });
});

it('shows no strip in Claude Manager itself', async () => {
  pretendPlatform('windows');
  const view = renderWithProviders(<RootLayout />);
  expect(await screen.findByRole('button', { name: '最小化' })).toBeVisible();
  expect(screen.queryByRole('region', { name: STRIP })).toBeNull();
  expect(document.documentElement).not.toHaveAttribute('data-linked');
  view.unmount();
});
