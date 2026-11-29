import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { GateProblem } from './GateProblem';
import type { AuthGateState } from './useAuthGate';

async function renderGate() {
  const retry = vi.fn();
  const gate = {
    screen: 'error',
    status: undefined,
    error: new DaemonError(apiError('disconnected', 'the connection to the daemon was lost')),
    retry: retry as unknown as AuthGateState['retry'],
    isRetrying: false,
  } satisfies AuthGateState;
  const connection = createMockConnection({ live: false, latency: 0 });
  const view = renderWithProviders(<GateProblem gate={gate} />, { connection });
  await screen.findByRole('heading', { level: 1, name: '無法取得登入狀態' });
  return { ...view, retry, host: connection.host };
}

/** A promise the test settles when it wants to. */
function deferred() {
  let resolve: () => void = () => {};
  let reject: (error: unknown) => void = () => {};
  const promise = new Promise<void>((settle, fail) => {
    resolve = settle;
    reject = fail;
  });
  return { promise, resolve, reject };
}

const RESTART = '重新啟動背景服務…';
const CONFIRM = { name: '重新啟動背景服務？' };

afterEach(() => toastQueue.clear());

describe('the window when the sign-in status never arrived', () => {
  it('keeps the error’s code and message under 「詳細資訊」', async () => {
    const { user } = await renderGate();
    expect(screen.getByText('請再試一次。如果一直發生，請查看記錄檔。')).toBeInTheDocument();
    expect(screen.getByText('disconnected')).not.toBeVisible();

    await user.click(screen.getByRole('button', { name: '詳細資訊' }));
    expect(screen.getByText('disconnected')).toBeVisible();
    expect(screen.getByText('the connection to the daemon was lost')).toBeVisible();
  });

  it('asks before restarting the background service, and cancelling leaves it alone', async () => {
    const { user, host } = await renderGate();
    const restart = vi.spyOn(host, 'restartBackgroundService');
    await user.click(screen.getByRole('button', { name: RESTART }));

    const dialog = await screen.findByRole('alertdialog', CONFIRM);
    expect(
      within(dialog).getByText('執行中的帳號都會停止，開著的對話與 Shell 也會結束。'),
    ).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: '取消' }));

    await waitFor(() => expect(screen.queryByRole('alertdialog', CONFIRM)).toBeNull());
    expect(restart).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: RESTART })).not.toHaveAttribute('data-pending');
  });

  it('shows the restart in progress, then reads the sign-in status again', async () => {
    const { user, host, retry } = await renderGate();
    const restarted = deferred();
    const restart = vi.spyOn(host, 'restartBackgroundService').mockReturnValue(restarted.promise);
    await user.click(screen.getByRole('button', { name: RESTART }));
    const dialog = await screen.findByRole('alertdialog', CONFIRM);
    await user.click(within(dialog).getByRole('button', { name: '重新啟動' }));

    expect(restart).toHaveBeenCalledTimes(1);
    const status = screen.getByRole('status');
    expect(status).toHaveTextContent('正在重新啟動背景服務，最多可能需要 1 分鐘…');
    expect(screen.getByRole('button', { name: RESTART })).toHaveAttribute('data-pending', 'true');
    expect(screen.getByRole('button', { name: '重試' })).toBeDisabled();
    expect(retry).not.toHaveBeenCalled();

    await act(async () => restarted.resolve());
    expect(retry).toHaveBeenCalledTimes(1);
    expect(await screen.findByText('背景服務已重新啟動')).toBeInTheDocument();
    expect(status).toBeEmptyDOMElement();
    expect(screen.getByRole('button', { name: '重試' })).toBeEnabled();
  });

  it('says why a restart failed, with its code and message under 「詳細資訊」', async () => {
    const { user, host, retry } = await renderGate();
    vi.spyOn(host, 'restartBackgroundService').mockRejectedValue(
      new DaemonError(apiError('busy', 'another restart is in progress')),
    );
    await user.click(screen.getByRole('button', { name: RESTART }));
    await user.click(
      within(await screen.findByRole('alertdialog', CONFIRM)).getByRole('button', {
        name: '重新啟動',
      }),
    );

    const status = screen.getByRole('status');
    expect(await within(status).findByText('無法重新啟動背景服務')).toBeInTheDocument();
    expect(within(status).getByText(/^Claude Manager 正在忙。/)).toBeInTheDocument();
    await user.click(within(status).getByRole('button', { name: '詳細資訊' }));
    expect(within(status).getByText('busy')).toBeVisible();
    expect(within(status).getByText('another restart is in progress')).toBeVisible();
    expect(retry).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: RESTART })).not.toHaveAttribute('data-pending');
  });

  it('shows the logs folder', async () => {
    const { user, host } = await renderGate();
    const reveal = vi.spyOn(host, 'revealLogs');
    await user.click(screen.getByRole('button', { name: '顯示記錄檔' }));
    expect(reveal).toHaveBeenCalledTimes(1);
  });

  it('copies the diagnostic info the shell gathers, and says so', async () => {
    const { user, host } = await renderGate();
    const collect = vi
      .spyOn(host, 'collectDiagnostics')
      .mockResolvedValue('Claude Manager 0.1.31\nmacOS 26.1');
    const copy = vi.spyOn(host, 'copyText').mockResolvedValue();
    await user.click(screen.getByRole('button', { name: '複製診斷資訊' }));

    expect(await screen.findByText('已複製診斷資訊')).toBeInTheDocument();
    expect(screen.getByText('個人資料已先遮蔽，可以直接貼給協助你的人。')).toBeInTheDocument();
    expect(collect).toHaveBeenCalledTimes(1);
    expect(copy).toHaveBeenCalledWith('Claude Manager 0.1.31\nmacOS 26.1');
  });

  it('says when the diagnostic info could not be gathered, and copies nothing', async () => {
    const { user, host } = await renderGate();
    vi.spyOn(host, 'collectDiagnostics').mockRejectedValue(
      new DaemonError(apiError('internal', 'could not read the logs folder')),
    );
    const copy = vi.spyOn(host, 'copyText');
    await user.click(screen.getByRole('button', { name: '複製診斷資訊' }));

    expect(await screen.findByText('無法複製診斷資訊')).toBeInTheDocument();
    expect(screen.getByText('發生了未預期的問題')).toBeInTheDocument();
    expect(copy).not.toHaveBeenCalled();
  });
});
