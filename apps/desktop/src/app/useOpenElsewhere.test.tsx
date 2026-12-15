import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { describeError } from '@/i18n/errorText';
import { type DesktopAppBridge, type DesktopStatus, provideDesktopApp } from '@/ipc/desktopApp';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { useInstances } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { DesktopApp, Language } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { type DialogsContextValue, useDialogs } from './dialogs';
import { useOpenElsewhere } from './useOpenElsewhere';

/** What the shell says of an open it refused because another Claude Manager shows the app. */
function shownElsewhere(app: DesktopApp = 'claude') {
  return apiError('busy', 'already open for this account', {
    account: '1',
    reason: 'open_elsewhere',
    ...(app === 'chrome' ? { app } : {}),
  });
}

const notClosed = () =>
  new DaemonError(apiError('busy', 'still open elsewhere', { reason: 'not_closed' }));

let dialogs: DialogsContextValue | null = null;

function Listener() {
  useInstances();
  useOpenElsewhere();
  dialogs = useDialogs();
  return null;
}

/**
 * A quiet mock daemon whose shell's statuses and taking over the test drives itself. `kept`:
 * what the shell says it has when the window asks, as for one it heard of before it listened;
 * `latency`: how long the daemon takes to say which accounts there are.
 */
async function setUp(
  options: {
    canTakeOver?: boolean;
    language?: Language;
    kept?: DesktopStatus[];
    latency?: number;
  } = {},
) {
  const listeners = new Set<(status: DesktopStatus) => void>();
  const takeOver = vi.fn(async (_instance: string, _app?: DesktopApp) => {});
  const dismiss = vi.fn(async (_instance: string, _app?: DesktopApp) => {});
  const statuses = vi.fn(async () => options.kept ?? []);
  const bridge: DesktopAppBridge = {
    isSupported: true,
    open: async () => {},
    ...(options.canTakeOver === false ? {} : { takeOver }),
    dismiss,
    statuses,
    onStatus: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
  const connection = createMockConnection({ live: false, latency: options.latency ?? 0 });
  provideDesktopApp(connection.host, bridge);
  const view = renderWithProviders(<Listener />, { connection, language: options.language });
  await waitFor(() => expect(view.queryClient.getQueryData(queryKeys.instances)).toBeDefined());
  const send = (status: DesktopStatus) =>
    act(() => {
      for (const listener of listeners) listener(status);
    });
  return { ...view, takeOver, dismiss, statuses, send };
}

const refusedChrome = (instance: string): DesktopStatus => ({
  instance,
  app: 'chrome',
  phase: 'failed',
  error: shownElsewhere('chrome'),
});

describe('an account’s app another Claude Manager shows', () => {
  it('asks whether to close it there and open it here, Cancel first', async () => {
    const { connection, send, unmount } = await setUp();
    const show = vi.spyOn(connection.host, 'showWindow');
    // Its own failures are said elsewhere; an account this window doesn't know is stale.
    await send({ ...refusedChrome(ids.work), error: apiError('internal', 'apt-get exited') });
    await send(refusedChrome('gone-account'));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(show).not.toHaveBeenCalled();

    await send(refusedChrome(ids.work));
    const dialog = await screen.findByRole('alertdialog', {
      name: 'Work 的 Chrome 正在另一台電腦或另一個視窗裡開著',
    });
    // Asked from the Dock or the taskbar, the window comes forward to ask.
    expect(show).toHaveBeenCalledTimes(1);
    expect(dialog).toHaveTextContent(
      '要關掉那邊的，在這裡開啟嗎？那邊的視窗會關閉，就像在那邊結束一樣。',
    );
    // Closing a window elsewhere is the weighty choice: the keyboard starts on Cancel.
    const buttons = within(dialog).getAllByRole('button');
    expect(buttons.map((button) => button.textContent)).toEqual(['取消', '關閉那邊並在這裡開啟']);
    expect(buttons[0]).toHaveFocus();
    expect(buttons[1]).toHaveAttribute('data-variant', 'primary');
    unmount();
  });

  it('names 桌面版 for Claude Desktop, in Simplified Chinese too', async () => {
    const { send, unmount } = await setUp({ language: 'zh-CN' });
    await send({ instance: ids.personal, phase: 'failed', error: shownElsewhere() });
    const dialog = await screen.findByRole('alertdialog', {
      name: 'Personal 的桌面版正在另一台电脑或另一个窗口里开着',
    });
    expect(dialog).toHaveTextContent('要关掉那边的，在这里打开吗？');
    expect(
      within(dialog)
        .getAllByRole('button')
        .map((button) => button.textContent),
    ).toEqual(['取消', '关闭那边并在这里打开']);
    unmount();
  });

  it('closes it there and opens it here when asked, waiting as long as that takes', async () => {
    const { send, takeOver, user, unmount } = await setUp();
    let finish = () => {};
    takeOver.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    await send(refusedChrome(ids.work));
    const dialog = await screen.findByRole('alertdialog', { name: /^Work 的 Chrome/ });
    const confirm = within(dialog).getByRole('button', { name: '關閉那邊並在這裡開啟' });
    await user.click(confirm);

    expect(takeOver.mock.calls).toEqual([[ids.work, 'chrome']]);
    expect(confirm).toHaveAttribute('data-pending');
    expect(within(dialog).getByRole('button', { name: '取消' })).toBeDisabled();
    expect(dialog).toHaveTextContent('可能要半分鐘。');
    // Esc waits too: it is already quitting there.
    await user.keyboard('{Escape}');
    expect(dialog).toBeVisible();
    // Another refusal of the same app meanwhile asks nothing more.
    await send(refusedChrome(ids.work));
    expect(confirm).toBeInTheDocument();
    expect(confirm).toHaveAttribute('data-pending');

    await act(async () => finish());
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(takeOver).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('asks the shell for Claude Desktop without naming an app', async () => {
    const { send, takeOver, user, unmount } = await setUp();
    await send({ instance: ids.personal, phase: 'failed', error: shownElsewhere() });
    const dialog = await screen.findByRole('alertdialog', { name: /^Personal 的桌面版/ });
    await user.click(within(dialog).getByRole('button', { name: '關閉那邊並在這裡開啟' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(takeOver.mock.calls).toEqual([[ids.personal, undefined]]);
    unmount();
  });

  it('leaves it there when the person cancels, and asks again the next time', async () => {
    const { send, takeOver, user, unmount } = await setUp();
    await send({ instance: ids.personal, phase: 'failed', error: shownElsewhere() });
    const dialog = await screen.findByRole('alertdialog', { name: /^Personal 的桌面版/ });
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(takeOver).not.toHaveBeenCalled();

    await send({ instance: ids.personal, phase: 'failed', error: shownElsewhere() });
    expect(await screen.findByRole('alertdialog', { name: /^Personal 的桌面版/ })).toBeVisible();
    unmount();
  });

  it('says it never quit there, keeps asking, and lets the person try again', async () => {
    const { send, takeOver, user, unmount } = await setUp();
    takeOver.mockRejectedValueOnce(notClosed());
    await send(refusedChrome(ids.work));
    const dialog = await screen.findByRole('alertdialog', { name: /^Work 的 Chrome/ });
    await user.click(within(dialog).getByRole('button', { name: '關閉那邊並在這裡開啟' }));

    const alert = await within(dialog).findByRole('alert');
    expect(alert).toHaveTextContent('沒能關掉那邊的 Chrome');
    expect(alert).toHaveTextContent(
      '那邊一直沒有結束，可能還在啟動。請到那邊關掉它，或稍後再試一次。',
    );
    expect(dialog).not.toHaveTextContent('可能要半分鐘。');
    expect(within(dialog).getByRole('button', { name: '取消' })).toBeEnabled();
    const again = within(dialog).getByRole('button', { name: '關閉那邊並在這裡開啟' });
    expect(again).not.toHaveAttribute('data-pending');

    await user.click(again);
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(takeOver).toHaveBeenCalledTimes(2);
    unmount();
  });

  it('explains any other failure as errors are explained everywhere', async () => {
    const { send, takeOver, user, unmount } = await setUp();
    const failure = apiError('instance_not_running', 'the account is stopped');
    takeOver.mockRejectedValueOnce(new DaemonError(failure));
    await send({ instance: ids.personal, phase: 'failed', error: shownElsewhere() });
    const dialog = await screen.findByRole('alertdialog', { name: /^Personal 的桌面版/ });
    await user.click(within(dialog).getByRole('button', { name: '關閉那邊並在這裡開啟' }));

    const alert = await within(dialog).findByRole('alert');
    expect(alert).toHaveTextContent('沒能關掉那邊的桌面版');
    expect(alert).toHaveTextContent(describeError(failure, 'zh-TW').hint);
    unmount();
  });

  it('leaves alone a dialog that took its place while it quit there', async () => {
    const { send, takeOver, user, unmount } = await setUp();
    let finish = () => {};
    takeOver.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    await send(refusedChrome(ids.work));
    const dialog = await screen.findByRole('alertdialog', { name: /^Work 的 Chrome/ });
    await user.click(within(dialog).getByRole('button', { name: '關閉那邊並在這裡開啟' }));
    act(() => dialogs?.open({ kind: 'startChoice', instanceId: ids.research }));
    const chooser = await screen.findByRole('dialog', { name: '啟動 Research' });

    await act(async () => finish());
    expect(chooser).toBeVisible();
    unmount();
  });

  it('asks about a refusal the shell kept from before this window listened', async () => {
    // A click on a pinned taskbar icon started the app: the shell was refused at once, before
    // this window was there to hear it, and the daemon names the accounts only later.
    const kept: DesktopStatus = {
      instance: ids.work,
      app: 'chrome',
      phase: 'failed',
      error: {
        code: 'busy',
        message: 'Google Chrome is already open for this account',
        params: { account: 'w1', app: 'chrome', reason: 'open_elsewhere' },
      },
    };
    const { unmount } = await setUp({ kept: [kept], latency: 40 });
    const dialog = await screen.findByRole('alertdialog', {
      name: 'Work 的 Chrome 正在另一台電腦或另一個視窗裡開著',
    });
    expect(within(dialog).getAllByRole('button')[0]).toHaveTextContent('取消');
    unmount();
  });

  it('asks nothing about kept statuses that are no refusal, or of accounts it does not know', async () => {
    const { statuses, unmount } = await setUp({
      kept: [
        { ...refusedChrome(ids.work), error: apiError('internal', 'apt-get exited') },
        { instance: 'gone-account', phase: 'failed', error: shownElsewhere() },
        { instance: ids.personal, phase: 'running' },
      ],
    });
    await waitFor(() => expect(statuses).toHaveBeenCalledTimes(1));
    await act(async () => {});
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });

  it('tells the shell when the person leaves it there, by Cancel or Esc', async () => {
    const { send, dismiss, takeOver, user, unmount } = await setUp();
    await send(refusedChrome(ids.work));
    const chrome = await screen.findByRole('alertdialog', { name: /^Work 的 Chrome/ });
    await user.click(within(chrome).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(dismiss.mock.calls).toEqual([[ids.work, 'chrome']]);

    await send({ instance: ids.personal, phase: 'failed', error: shownElsewhere() });
    await screen.findByRole('alertdialog', { name: /^Personal 的桌面版/ });
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(dismiss.mock.calls).toEqual([
      [ids.work, 'chrome'],
      [ids.personal, undefined],
    ]);
    expect(takeOver).not.toHaveBeenCalled();
    unmount();
  });

  it('tells the shell nothing more once it opened here, or when another dialog took its place', async () => {
    const { send, dismiss, takeOver, user, unmount } = await setUp();
    await send(refusedChrome(ids.work));
    const chrome = await screen.findByRole('alertdialog', { name: /^Work 的 Chrome/ });
    await user.click(within(chrome).getByRole('button', { name: '關閉那邊並在這裡開啟' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(takeOver).toHaveBeenCalledTimes(1);

    await send({ instance: ids.personal, phase: 'failed', error: shownElsewhere() });
    await screen.findByRole('alertdialog', { name: /^Personal 的桌面版/ });
    act(() => dialogs?.open({ kind: 'startChoice', instanceId: ids.research }));
    await screen.findByRole('dialog', { name: '啟動 Research' });
    expect(dismiss).not.toHaveBeenCalled();
    unmount();
  });

  it('says so when no folder could be had to close it there from', async () => {
    const { send, takeOver, user, unmount } = await setUp();
    const failure = apiError('too_many_folders', 'the shared folder limit is reached', {
      limit: '5',
      step: 'shared_folder',
    });
    takeOver.mockRejectedValueOnce(new DaemonError(failure));
    await send(refusedChrome(ids.work));
    const dialog = await screen.findByRole('alertdialog', { name: /^Work 的 Chrome/ });
    await user.click(within(dialog).getByRole('button', { name: '關閉那邊並在這裡開啟' }));

    const alert = await within(dialog).findByRole('alert');
    const { title, hint } = describeError(failure, 'zh-TW');
    expect(alert).toHaveTextContent('沒能關掉那邊的 Chrome');
    expect(alert).toHaveTextContent(
      `要關掉那邊，需要一個和這個帳號共用的資料夾，但沒能準備好：${title}。${hint}`,
    );
    unmount();
  });

  it('only says where it is open when nothing here can take it over', async () => {
    const { send, user, unmount } = await setUp({ canTakeOver: false });
    await send(refusedChrome(ids.work));
    const dialog = await screen.findByRole('alertdialog', { name: /^Work 的 Chrome/ });
    expect(dialog).toHaveTextContent('請先到那邊關掉它，再在這裡開啟。');
    expect(
      within(dialog)
        .getAllByRole('button')
        .map((button) => button.textContent),
    ).toEqual(['知道了']);
    await user.click(within(dialog).getByRole('button', { name: '知道了' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    unmount();
  });
});
