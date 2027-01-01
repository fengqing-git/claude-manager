import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { OnboardingPage } from './OnboardingPage';
import { isOnboardingDeferred, storedStep } from './onboardingSession';

const WELCOME = '同時使用多個 Claude、Codex 和 Antigravity 帳號';

describe('OnboardingPage', () => {
  it('speaks of Claude and Codex until it is known whose agents there are', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const real = connection.client.call.bind(connection.client);
    connection.client.call = ((method: 'system.status', params: never) =>
      (method as string) === 'chat.hello'
        ? new Promise(() => {})
        : real(method, params)) as typeof connection.client.call;
    const { unmount } = renderWithProviders(<OnboardingPage />, {
      path: '/welcome?step=welcome',
      connection,
    });
    expect(
      await screen.findByRole('heading', { level: 1, name: '同時使用多個 Claude 和 Codex 帳號' }),
    ).toBeInTheDocument();
    unmount();
  });

  it('goes from the welcome to the terminal commands, and remembers where it is', async () => {
    const { user, router, unmount } = renderWithProviders(<OnboardingPage />, {
      path: '/welcome?step=welcome',
    });
    expect(await screen.findByRole('heading', { level: 1, name: WELCOME })).toBeInTheDocument();
    expect(screen.getByText('第 1 步，共 3 步：歡迎')).toBeInTheDocument();
    const commands = ['claude1', 'codex1', 'agy1'].map((name) =>
      screen.getByText(name, { selector: 'code' }),
    );
    expect(commands[0]?.parentElement).toHaveTextContent(
      '在任何終端機用 claude1、codex1 或 agy1 開啟',
    );

    await user.click(screen.getByRole('button', { name: '開始' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: '安裝終端機指令' }),
    ).toBeInTheDocument();
    expect(router.state.location.search).toEqual({ step: 'commands' });
    expect(storedStep()).toBe('commands');
    unmount();
  });

  it('ends on the Linux download, which can be finished right away', async () => {
    const { user, router, unmount } = renderWithProviders(<OnboardingPage />, {
      path: '/welcome?step=linux',
    });
    expect(await screen.findByRole('heading', { level: 1, name: '下載沙箱' })).toBeInTheDocument();
    expect(screen.getByText('第 3 步，共 3 步：下載沙箱')).toBeInTheDocument();
    // The download goes on in the background, so the app can be opened at once.
    const finish = screen.getByRole('button', { name: '開始使用' });
    expect(finish).toBeEnabled();
    expect(screen.queryByRole('heading', { name: '新增代理伺服器' })).toBeNull();

    await user.click(screen.getByRole('button', { name: '上一步' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: '安裝終端機指令' }),
    ).toBeInTheDocument();
    await user.click(screen.getByRole('link', { name: '稍後再說' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/'));
    unmount();
  });

  it('finishes from the Linux download straight into the app', async () => {
    const { user, router, unmount } = renderWithProviders(<OnboardingPage />, {
      path: '/welcome?step=linux',
    });
    await user.click(await screen.findByRole('button', { name: '開始使用' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/accounts'));
    unmount();
  });

  it('starts over at the welcome for a step that no longer exists, and can be put off', async () => {
    const { user, router, unmount } = renderWithProviders(<OnboardingPage />, {
      path: '/welcome?step=account',
    });
    expect(await screen.findByRole('heading', { level: 1, name: WELCOME })).toBeInTheDocument();
    await user.click(screen.getByRole('link', { name: '稍後再說' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/'));
    expect(isOnboardingDeferred()).toBe(true);
    unmount();
  });
});
