import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { DaemonClient } from '@/ipc/client';
import { createMockConnection } from '@/ipc/mock';
import type { BrowserStatus, InstanceState, InstanceStatus, InstanceView } from '@/ipc/types';
import { pretendPlatform, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TransferSection } from './TransferSection';

function stoppedAccount(): InstanceView {
  const view = sampleInstance('work');
  return {
    ...view,
    instance: { ...view.instance, shareSessions: true, syncHostSessions: true },
    status: {
      ...view.status,
      state: { kind: 'stopped' },
      sessions: 0,
    },
  };
}

describe('account environment transfer', () => {
  it.each([
    [false, false],
    [true, false],
    [false, true],
    [true, true],
  ])('allows stopped accounts with sharing=%s and host sync=%s', async (share, sync) => {
    const view = stoppedAccount();
    view.instance.shareSessions = share;
    view.instance.syncHostSessions = sync;
    const { user, unmount } = renderWithProviders(<TransferSection view={view} />);
    const button = await screen.findByRole('button', { name: '匯出帳號…' });
    await waitFor(() => expect(button).toBeEnabled());
    await user.click(button);
    expect(await screen.findByRole('heading', { name: '匯出「Work」' })).toBeVisible();
    expect(screen.getByRole('dialog')).toHaveTextContent('不包含/resume 對話歷史');
    unmount();
  });

  it.each<InstanceState>([
    { kind: 'starting', phase: 'startingLinux' },
    { kind: 'running' },
    { kind: 'stopping' },
    { kind: 'deleting' },
  ])('blocks a $kind Linux VM', async (state) => {
    const view = stoppedAccount();
    view.status.state = state;
    await expectBlocked(view.status);
  });

  it('blocks active sessions even when the VM reports stopped', async () => {
    const view = stoppedAccount();
    view.status.sessions = 1;
    await expectBlocked(view.status);
  });

  it.each<BrowserStatus['state']>(['starting', 'running', 'stopping', 'failed'])(
    'blocks a %s browser while Linux is stopped',
    async (state) => {
      const view = stoppedAccount();
      const connection = createMockConnection({ live: false, latency: 0 });
      const original = connection.client.call.bind(connection.client);
      const subscribe = connection.client.subscribe.bind(connection.client);
      const browser: BrowserStatus = {
        instance: view.instance.id,
        state,
        unavailable: null,
        error: null,
        fingerprintVersion: 1,
      };
      connection.client.subscribe = (listener) =>
        subscribe((event) => {
          if (event.event === 'snapshot') {
            event.data.browsers = event.data.browsers.filter(
              (item) => item.instance !== browser.instance,
            );
            event.data.browsers.push(browser);
          }
          listener(event);
        });
      let queried = false;
      connection.client.call = ((method: string, params: unknown) => {
        if (method === 'browser.status') {
          queried = true;
          return Promise.resolve(browser);
        }
        return original(method as never, params as never);
      }) as DaemonClient['call'];
      const { user, unmount } = renderWithProviders(<TransferSection view={view} />, {
        connection,
      });
      await waitFor(() => expect(queried).toBe(true));
      const button = screen.getByRole('button', { name: '匯出帳號…' });
      expect(button).toBeDisabled();
      await user.click(button);
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
      unmount();
    },
  );

  it('opens the Windows scope from the section on Windows', async () => {
    pretendPlatform('windows');
    const { user, unmount } = renderWithProviders(<TransferSection view={stoppedAccount()} />);
    const button = await screen.findByRole('button', { name: '匯出帳號…' });
    await waitFor(() => expect(button).toBeEnabled());
    expect(screen.getByText('保留來源帳號，不含 /resume 對話歷史')).toBeVisible();
    await user.click(button);
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('開著的 Claude 對話、共用資料夾內容');
    expect(dialog).toHaveTextContent('Windows 認證管理員（DPAPI）');
    expect(dialog).not.toHaveTextContent(/Mac|鑰匙圈/);
    unmount();
  });

  it('imports another account from the same section, even while this one runs', async () => {
    const view = stoppedAccount();
    view.status.state = { kind: 'running' };
    const { user, unmount } = renderWithProviders(<TransferSection view={view} />);
    await user.click(await screen.findByRole('button', { name: '匯入帳號…' }));
    expect(await screen.findByRole('heading', { name: '匯入帳號環境' })).toBeVisible();
    unmount();
  });
});

describe('exporting a company-managed seat', () => {
  const REASON =
    '這個帳號登入的是公司管理的 Claude 帳號。公司不允許匯出、匯入或在這裡使用這類帳號的副本。如有需要，請洽詢公司。';

  it.each([
    ['signed in to such a seat', { copyRestricted: true }],
    ['an imported copy of one', { copyRestricted: true, copyBlocked: true }],
  ])('is not offered for an account %s, and says why', async (_, flags) => {
    const view = stoppedAccount();
    Object.assign(view.status, flags);
    const { user, unmount } = renderWithProviders(<TransferSection view={view} />);
    const button = await screen.findByRole('button', { name: '匯出帳號…' });
    expect(button).toBeDisabled();
    expect(screen.getByText(REASON)).toBeVisible();
    expect(screen.queryByText('先停止帳號，並關閉工作階段與帳號瀏覽器')).toBeNull();
    expect(screen.queryByText('保留來源帳號，不含 /resume 對話歷史')).toBeNull();
    await user.click(button);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    // Bringing another account in is a separate matter.
    await user.click(screen.getByRole('button', { name: '匯入帳號…' }));
    expect(await screen.findByRole('heading', { name: '匯入帳號環境' })).toBeVisible();
    unmount();
  });

  it('gives the company’s reason over the stop-first hint while the account runs', async () => {
    const view = stoppedAccount();
    view.status.state = { kind: 'running' };
    view.status.sessions = 2;
    view.status.copyRestricted = true;
    const { unmount } = renderWithProviders(<TransferSection view={view} />);
    expect(await screen.findByText(REASON)).toBeVisible();
    expect(screen.queryByText('先停止帳號，並關閉工作階段與帳號瀏覽器')).toBeNull();
    unmount();
  });

  it('reads in the interface language', async () => {
    const view = stoppedAccount();
    view.status.copyRestricted = true;
    const { unmount } = renderWithProviders(<TransferSection view={view} />, { language: 'en' });
    expect(await screen.findByRole('button', { name: 'Export account…' })).toBeDisabled();
    expect(
      screen.getByText(
        'This account is signed in to a company-managed Claude account. Your company doesn’t allow copies of these accounts to be exported, imported or used here. If you need one, ask your company.',
      ),
    ).toBeVisible();
    unmount();
  });
});

async function expectBlocked(status: InstanceStatus) {
  const { user, unmount } = renderWithProviders(
    <TransferSection view={{ ...stoppedAccount(), status }} />,
  );
  const button = await screen.findByRole('button', { name: '匯出帳號…' });
  expect(button).toBeDisabled();
  expect(screen.getByText('先停止帳號，並關閉工作階段與帳號瀏覽器')).toBeVisible();
  await user.click(button);
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  unmount();
}
