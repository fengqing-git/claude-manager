import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { getUiPreferences, setUiPreferences } from '@/app/uiPreferences';
import { type DesktopAppBridge, type DesktopStatus, provideDesktopApp } from '@/ipc/desktopApp';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { OverviewPage } from '../OverviewPage';

/** A shell whose statuses the test sends itself. */
function shellWith(initial: DesktopStatus[] = []) {
  const listeners = new Set<(status: DesktopStatus) => void>();
  const bridge = {
    isSupported: true,
    open: vi.fn(async (_instance: string) => {}),
    statuses: vi.fn(async () => initial),
    onStatus: (listener: (status: DesktopStatus) => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  } satisfies DesktopAppBridge;
  const connection = createMockConnection({ live: false, latency: 0 });
  provideDesktopApp(connection.host, bridge);
  const send = (status: DesktopStatus) =>
    act(() => {
      for (const listener of listeners) listener(status);
    });
  return { bridge, connection, send };
}

async function rowOf(name: string): Promise<HTMLElement> {
  const button = await screen.findByRole('button', { name: `開啟 ${name} 的桌面版` });
  const row = button.closest('li');
  if (!row) throw new Error(`Missing the row of ${name}`);
  return row;
}

describe('Claude Desktop from the overview', () => {
  it('says how far it is under the row, then steps aside once its windows are up', async () => {
    const { bridge, connection, send } = shellWith();
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    try {
      const row = await rowOf('Research');
      const button = within(row).getByRole('button', { name: '開啟 Research 的桌面版' });
      await user.click(button);
      expect(bridge.open).toHaveBeenCalledWith(ids.research);

      await send({ instance: ids.research, phase: 'starting', bootPhase: 'checkingProxy' });
      expect(within(row).getByText('正在啟動沙箱…')).toBeVisible();
      expect(button).toHaveAttribute('data-pending');

      await send({ instance: ids.research, phase: 'installing', received: 1_200_000 });
      expect(within(row).getByText('正在安裝桌面版')).toBeVisible();
      expect(within(row).getByText('已下載 1.2 MB')).toBeVisible();
      await send({
        instance: ids.research,
        phase: 'installing',
        received: 42_000_000,
        total: 184_000_000,
      });
      expect(within(row).getByText('42 MB／184 MB')).toBeVisible();

      await send({ instance: ids.research, phase: 'opening' });
      expect(within(row).getByText('正在開啟桌面版…')).toBeVisible();

      await send({ instance: ids.research, phase: 'running' });
      expect(within(row).queryByText(/正在(安裝|開啟)桌面版|正在啟動沙箱/)).toBeNull();
      expect(button).not.toHaveAttribute('data-pending');
    } finally {
      unmount();
      connection.dispose();
    }
  });

  it('reminds a company account off its seat to sign in, until closed for it', async () => {
    setUiPreferences({ desktopListTipDismissed: true, desktopSeatNoticeDismissed: {} });
    const { connection, send } = shellWith();
    connection.scenarios.seatSignedOut(1, true);
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    try {
      const work = await rowOf('Work');
      const text = 'Work 是公司管理的帳號，但它的 Claude Code 沒有登入公司帳號。';
      expect(within(work).queryByText(text, { exact: false })).toBeNull();

      await send({ instance: ids.work, phase: 'opening' });
      const notice = within(work).getByText(text, { exact: false }).closest('[role="status"]');
      if (!(notice instanceof HTMLElement)) throw new Error('Missing the reminder');
      expect(notice).toHaveTextContent(
        '請打開終端機，用 /login 登入公司帳號；終端機沒有登入任何帳號時，在桌面版登入公司帳號、開一個 Code 對話也可以。',
      );
      expect(within(notice).getByRole('button', { name: '打開終端機' })).toBeVisible();

      // An account that was never the company's hears nothing.
      const research = await rowOf('Research');
      await send({ instance: ids.research, phase: 'running' });
      expect(within(research).queryByText(text, { exact: false })).toBeNull();

      // Claude Desktop itself is on the seat.
      await act(async () => connection.scenarios.seatFromDesktop(1));
      await waitFor(() => expect(within(work).queryByText(text, { exact: false })).toBeNull());
      await act(async () => connection.scenarios.seatSignedOut(1, true));
      const again = await within(work).findByText(text, { exact: false });
      const reminder = again.closest('[role="status"]');
      if (!(reminder instanceof HTMLElement)) throw new Error('Missing the reminder');

      await user.click(within(reminder).getByRole('button', { name: '關閉' }));
      expect(within(work).queryByText(text, { exact: false })).toBeNull();
      expect(getUiPreferences().desktopSeatNoticeDismissed).toEqual({ [ids.work]: true });
    } finally {
      setUiPreferences({ desktopListTipDismissed: false, desktopSeatNoticeDismissed: {} });
      unmount();
      connection.dispose();
    }
  });

  it('keeps the reminder away while the terminal is on the company seat', async () => {
    setUiPreferences({ desktopListTipDismissed: true, desktopSeatNoticeDismissed: {} });
    const { connection, send } = shellWith();
    const { unmount } = renderWithProviders(<OverviewPage />, { connection });
    try {
      const work = await rowOf('Work');
      await send({ instance: ids.work, phase: 'running' });
      await waitFor(() => expect(within(work).queryByRole('status')).toBeNull());
    } finally {
      setUiPreferences({ desktopListTipDismissed: false });
      unmount();
      connection.dispose();
    }
  });

  it('tells how to list conversations from elsewhere once its windows are up, until closed', async () => {
    setUiPreferences({ desktopListTipDismissed: false });
    const { connection, send } = shellWith();
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    try {
      const row = await rowOf('Research');
      await send({ instance: ids.research, phase: 'opening' });
      expect(within(row).queryByRole('note')).toBeNull();

      await send({ instance: ids.research, phase: 'running' });
      const tip = within(row).getByRole('note');
      expect(tip).toHaveTextContent('桌面版左側清單只列它自己開的對話');
      expect(tip).toHaveTextContent('選單HelpTroubleshootingImport Claude Code CLI Sessions…');
      expect(tip).toHaveTextContent('之後有新的對話，再匯入一次即可。');

      await user.click(within(tip).getByRole('button', { name: '關閉' }));
      expect(within(row).queryByRole('note')).toBeNull();
      expect(getUiPreferences().desktopListTipDismissed).toBe(true);

      // Closed once, it stays away for every account.
      const work = await rowOf('Work');
      await send({ instance: ids.work, phase: 'running' });
      expect(within(work).queryByRole('note')).toBeNull();
    } finally {
      setUiPreferences({ desktopListTipDismissed: false });
      unmount();
      connection.dispose();
    }
  });

  it('explains a failure in place and tries again from there', async () => {
    const { bridge, connection, send } = shellWith();
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    try {
      const row = await rowOf('Work');
      await send({
        instance: ids.work,
        phase: 'failed',
        error: { code: 'internal', message: 'apt-get exited with status 100' },
      });
      expect(within(row).getByText('無法開啟 Work 的桌面版')).toBeVisible();
      await user.click(within(row).getByRole('button', { name: '重試' }));
      expect(bridge.open).toHaveBeenCalledWith(ids.work);
      expect(within(row).queryByText('無法開啟 Work 的桌面版')).toBeNull();
    } finally {
      unmount();
      connection.dispose();
    }
  });

  it('explains an open the shell refused without a status', async () => {
    const { bridge, connection } = shellWith();
    bridge.open.mockRejectedValueOnce(new DaemonError({ code: 'internal', message: 'no session' }));
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    try {
      const row = await rowOf('Personal');
      await user.click(within(row).getByRole('button', { name: '開啟 Personal 的桌面版' }));
      expect(await within(row).findByText('無法開啟 Personal 的桌面版')).toBeVisible();
    } finally {
      unmount();
      connection.dispose();
    }
  });

  it('leaves to its own question an open refused because another Claude Manager shows it', async () => {
    const { bridge, connection, send } = shellWith();
    const refusal = {
      code: 'busy' as const,
      message: 'Claude Desktop is already open for this account',
      params: { account: '2', reason: 'open_elsewhere' },
    };
    bridge.open.mockRejectedValueOnce(new DaemonError(refusal));
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    try {
      const row = await rowOf('Personal');
      const button = within(row).getByRole('button', { name: '開啟 Personal 的桌面版' });
      await user.click(button);
      await send({ instance: ids.personal, phase: 'starting' });
      await send({ instance: ids.personal, phase: 'failed', error: refusal });
      await waitFor(() => expect(button).not.toHaveAttribute('data-pending'));
      expect(within(row).queryByText('無法開啟 Personal 的桌面版')).toBeNull();
      expect(within(row).queryByText('正在啟動沙箱…')).toBeNull();
      expect(toastQueue.visibleToasts).toHaveLength(0);
    } finally {
      toastQueue.clear();
      unmount();
      connection.dispose();
    }
  });

  it('opens from the account menu too, reminding a team-managed seat how to sign in', async () => {
    const { bridge, connection } = shellWith();
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    try {
      const personal = await rowOf('Personal');
      await user.click(within(personal).getByRole('button', { name: 'Personal 的動作' }));
      const plain = await screen.findByRole('menuitem', { name: '開啟桌面版' });
      expect(plain).not.toHaveTextContent('請用這個帳號登入');
      await user.keyboard('{Escape}');
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());

      // Work's seat is team-managed.
      const work = await rowOf('Work');
      await user.click(within(work).getByRole('button', { name: 'Work 的動作' }));
      const item = await screen.findByRole('menuitem', { name: /^開啟桌面版/ });
      expect(within(item).getByText('請用這個帳號登入')).toBeVisible();
      await user.click(item);
      expect(bridge.open).toHaveBeenCalledWith(ids.work);
    } finally {
      unmount();
      connection.dispose();
    }
  });

  it('picks up where the shell is after a reload, and ignores accounts it does not know', async () => {
    const { connection, send } = shellWith([
      { instance: ids.personal, phase: 'installing', received: 9_000_000, total: 184_000_000 },
    ]);
    const { unmount } = renderWithProviders(<OverviewPage />, { connection });
    try {
      const row = await rowOf('Personal');
      expect(await within(row).findByText('9 MB／184 MB')).toBeVisible();
      await send({ instance: 'gone-account', phase: 'opening' });
      expect(screen.queryByText('正在開啟桌面版…')).toBeNull();
    } finally {
      unmount();
      connection.dispose();
    }
  });

  it('cannot be pressed where this computer cannot show it', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    provideDesktopApp(connection.host, {
      isSupported: false,
      open: async () => {},
      statuses: async () => [],
      onStatus: () => () => {},
    });
    const { unmount } = renderWithProviders(<OverviewPage />, { connection });
    try {
      const button = await screen.findByRole('button', { name: '開啟 Work 的桌面版' });
      expect(button).toBeDisabled();
    } finally {
      unmount();
      connection.dispose();
    }
  });
});

describe('the mock shell', () => {
  it('fails once when told to, then installs and opens', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { desktopApp } = connection;
    const heard: DesktopStatus[] = [];
    desktopApp.onStatus((status) => heard.push(status));
    try {
      desktopApp.failNextInstall(ids.personal, { code: 'internal', message: 'apt' });
      await expect(desktopApp.open(ids.personal)).rejects.toMatchObject({
        apiError: { code: 'internal' },
      });
      await waitFor(() => expect(heard.at(-1)).toMatchObject({ phase: 'failed' }));
      expect(heard[0]?.phase).toBe('installing');

      heard.length = 0;
      await desktopApp.open(ids.personal);
      await waitFor(() => expect(heard.at(-1)?.phase).toBe('running'));
      const installing = heard.filter((status) => status.phase === 'installing');
      expect(installing.some((status) => status.total === undefined && status.received)).toBe(true);
      expect(installing.at(-1)).toMatchObject({ received: 183_900_000, total: 183_900_000 });
      expect(heard.at(-2)?.phase).toBe('opening');

      // Work has it installed already.
      heard.length = 0;
      await desktopApp.open(ids.work);
      await waitFor(() => expect(heard.at(-1)?.phase).toBe('running'));
      expect(heard.map((status) => status.phase)).toEqual(['opening', 'running']);

      desktopApp.closeWindows(ids.personal);
      expect(await desktopApp.statuses()).toEqual([{ instance: ids.work, phase: 'running' }]);
    } finally {
      connection.dispose();
    }
  });
});
