import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AppLayout } from './AppLayout';
import { WindowControls } from './WindowControls';

describe('the Windows title bar', () => {
  it('minimizes, maximizes and restores, and closes, outside the Tab order', async () => {
    const view = renderWithProviders(<WindowControls />);
    const { windowFrame } = view.connection.host;
    const minimize = vi.spyOn(windowFrame, 'minimize');
    const close = vi.spyOn(windowFrame, 'close');
    const { user } = view;

    await user.click(await screen.findByRole('button', { name: '最小化' }));
    expect(minimize).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: '最大化' }));
    expect(await screen.findByRole('button', { name: '向下還原' })).toHaveAttribute(
      'tabindex',
      '-1',
    );
    await user.click(screen.getByRole('button', { name: '向下還原' }));
    await waitFor(() => expect(screen.getByRole('button', { name: '最大化' })).toBeVisible());
    await user.click(screen.getByRole('button', { name: '關閉' }));
    expect(close).toHaveBeenCalledTimes(1);
    view.unmount();
  });

  it('puts the app’s mark in the sidebar’s corner instead of window buttons', async () => {
    pretendPlatform('windows');
    const view = renderWithProviders(<AppLayout />, { path: '/accounts' });
    await screen.findByRole('navigation', { name: '側邊欄' });
    expect(view.container.querySelector('[class*="appTitle"]')).toHaveTextContent('Claude Manager');
    expect(view.container.querySelector('[class*="lights"]')).toBeNull();
    view.unmount();
  });

  it('keeps the Mac’s window buttons on a Mac', async () => {
    pretendPlatform('mac');
    const view = renderWithProviders(<AppLayout />, { path: '/accounts' });
    await screen.findByRole('navigation', { name: '側邊欄' });
    expect(view.container.querySelector('[class*="appTitle"]')).toBeNull();
    expect(view.container.querySelector('[class*="lights"]')).not.toBeNull();
    view.unmount();
  });
});
