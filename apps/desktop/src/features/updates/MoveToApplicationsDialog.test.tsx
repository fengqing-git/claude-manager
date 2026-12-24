import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useDialogs } from '@/app/dialogs';
import { keepLastPlace, lastPlace } from '@/app/lastPlace';
import { setDraftText } from '@/features/claudeChat/draft/draftStore';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { installChatHosting } from '@/features/terminal/chatHosting';
import { holdChatHost, resetChatHosts } from '@/features/terminal/chatHosts';
import { resetHostRecords } from '@/features/terminal/hostRecord';
import type { DaemonClient } from '@/ipc/client';
import { apiError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { MOCK_APPLICATIONS_APP, MOCK_DOWNLOADED_APP } from '@/ipc/mock/appLocation';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { forgetChats, openChat } from './updateTestKit';

const TITLE = '要把 Claude Manager 移到「應用程式」資料夾嗎？';
const MOVE = '移到應用程式資料夾並重新開啟…';

async function quietConnection() {
  const connection = createMockConnection({ live: false, latency: 0 });
  await connection.client.call('instance.list', null);
  return connection;
}

let stopHosting = () => {};

/** A chat tab the background service holds, as the main window keeps one. */
async function heldChat({ client, host }: MockConnection) {
  const tabId = openChat(1, '修正登入流程');
  const held = await client.call('chatHost.create', {
    instance: ids.work,
    cwd: '/Users/me/Developer/app',
    record: { v: 1, tab: { id: tabId, order: 0, title: 'app' } },
  });
  holdChatHost(tabId, held, client);
  stopHosting = installChatHosting(client, host.appVersion);
  /** What the background service has of its message box. */
  const keptDraft = async () => {
    const hosts = await client.call('chatHost.list', { instance: ids.work });
    const chat = hosts.find((other) => other.id === held.id)?.record.chat;
    return (chat as { draft?: string } | undefined)?.draft;
  };
  return { tabId, keptDraft };
}

afterEach(() => {
  stopHosting();
  forgetChats();
  resetHostRecords();
  resetChatHosts();
  vi.useRealTimers();
});

function OpenDialog() {
  const dialogs = useDialogs();
  return (
    <button type="button" onClick={() => dialogs.open({ kind: 'moveToApplications' })}>
      open
    </button>
  );
}

describe('an app that can’t update where it runs', () => {
  it('offers moving it, the best fix last, and showing it in Finder', async () => {
    const connection = await quietConnection();
    const reveal = vi.spyOn(connection.host, 'revealInFinder');
    const error = apiError('update_location_read_only', 'read-only', {
      path: MOCK_DOWNLOADED_APP,
      applications: MOCK_APPLICATIONS_APP,
    });
    const { user, unmount } = renderWithProviders(<ErrorNotice error={error} />, { connection });

    expect(await screen.findByText('Claude Manager 目前無法自動更新')).toBeInTheDocument();
    const finder = screen.getByRole('button', { name: '在 Finder 中顯示' });
    const move = screen.getByRole('button', { name: MOVE });
    expect(finder.compareDocumentPosition(move) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(move).toHaveAttribute('data-variant', 'primary');

    await user.click(finder);
    expect(reveal).toHaveBeenCalledWith(MOCK_DOWNLOADED_APP);
    await user.click(move);
    expect(await screen.findByRole('alertdialog', { name: TITLE })).toBeInTheDocument();
    unmount();
  });

  it('only shows it in Finder when moving it can’t work', async () => {
    const connection = await quietConnection();
    const error = apiError('update_location_read_only', 'read-only', {
      path: MOCK_APPLICATIONS_APP,
    });
    const { unmount } = renderWithProviders(<ErrorNotice error={error} />, { connection });
    expect(await screen.findByRole('button', { name: '在 Finder 中顯示' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: MOVE })).toBeNull();
    unmount();
  });
});

describe('the move dialog', () => {
  it('says which accounts stop, waits while moving, and closes once moved', async () => {
    const connection = await quietConnection();
    connection.scenarios.appUpdate('readOnlyLocation');
    let finish = () => {};
    const move = vi
      .spyOn(connection.host, 'moveToApplications')
      .mockImplementation(() => new Promise<void>((resolve) => (finish = resolve)));
    const { user, unmount } = renderWithProviders(<OpenDialog />, { connection });
    await user.click(await screen.findByRole('button', { name: 'open' }));

    // The mock starts with Work and Personal running, and Client A starting.
    const dialog = await screen.findByRole('alertdialog', { name: TITLE });
    expect(dialog).toHaveTextContent('會先結束，移到「應用程式」資料夾，再從那裡重新開啟');
    expect(dialog).toHaveTextContent('3 個執行中的帳號會停止');
    const cancel = within(dialog).getByRole('button', { name: '取消' });
    expect(cancel).toHaveFocus();

    const confirm = within(dialog).getByRole('button', { name: '移動並重新開啟' });
    await user.click(confirm);
    expect(move).toHaveBeenCalledTimes(1);
    expect(confirm).toHaveAttribute('data-pending', 'true');
    expect(cancel).toBeDisabled();
    expect(within(dialog).getByRole('status')).toHaveTextContent('正在移動');
    // Moving can't be walked away from halfway.
    await user.keyboard('{Escape}');
    expect(screen.getByRole('alertdialog', { name: TITLE })).toBeInTheDocument();

    finish();
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    unmount();
  });

  it('keeps the place on screen for the app opened there, just moved to as it is', async () => {
    const connection = await quietConnection();
    connection.scenarios.appUpdate('readOnlyLocation');
    let kept: ReturnType<typeof lastPlace> = null;
    const move = vi.spyOn(connection.host, 'moveToApplications').mockImplementation(async () => {
      kept = lastPlace();
    });
    const { user, unmount } = renderWithProviders(<OpenDialog />, { connection });
    await user.click(await screen.findByRole('button', { name: 'open' }));
    const dialog = await screen.findByRole('alertdialog', { name: TITLE });

    keepLastPlace({ account: 'a-1', tab: 'tab-1' });
    expect(lastPlace()).toBeNull();
    await user.click(within(dialog).getByRole('button', { name: '移動並重新開啟' }));
    await waitFor(() => expect(move).toHaveBeenCalledTimes(1));
    expect(kept).toEqual({ account: 'a-1', tab: 'tab-1' });
    unmount();
  });

  it('keeps what was just typed for the app opened there', async () => {
    const connection = await quietConnection();
    connection.scenarios.appUpdate('readOnlyLocation');
    const { tabId, keptDraft } = await heldChat(connection);
    let kept: string | undefined;
    const move = vi.spyOn(connection.host, 'moveToApplications').mockImplementation(async () => {
      kept = await keptDraft();
    });
    const { user, unmount } = renderWithProviders(<OpenDialog />, { connection });
    await user.click(await screen.findByRole('button', { name: 'open' }));
    const dialog = await screen.findByRole('alertdialog', { name: TITLE });

    // The first words are kept at once; what is typed after them waits for a pause.
    setDraftText(tabId, '先看');
    await waitFor(async () => expect(await keptDraft()).toBe('先看'));
    setDraftText(tabId, '先看登入流程');
    await user.click(within(dialog).getByRole('button', { name: '移動並重新開啟' }));
    await waitFor(() => expect(kept).toBe('先看登入流程'));
    expect(move).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('moves all the same when what was typed can’t be kept', async () => {
    vi.useFakeTimers({
      shouldAdvanceTime: true,
      toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'],
    });
    const connection = await quietConnection();
    connection.scenarios.appUpdate('readOnlyLocation');
    const { client } = connection;
    const { tabId } = await heldChat(connection);
    setDraftText(tabId, '先看');
    const call = client.call.bind(client);
    const noAnswer = new Promise(() => {});
    vi.spyOn(client, 'call').mockImplementation(((method, params) =>
      method === 'chatHost.update' ? noAnswer : call(method, params)) as DaemonClient['call']);
    const move = vi.spyOn(connection.host, 'moveToApplications').mockResolvedValue();
    const { unmount } = renderWithProviders(<OpenDialog />, { connection });
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    await user.click(await screen.findByRole('button', { name: 'open' }));
    const dialog = await screen.findByRole('alertdialog', { name: TITLE });

    setDraftText(tabId, '先看登入流程');
    // By now the words wait for their write, which gets no answer.
    await act(() => vi.advanceTimersByTimeAsync(300));
    await user.click(within(dialog).getByRole('button', { name: '移動並重新開啟' }));
    await act(() => vi.advanceTimersByTimeAsync(2000));
    expect(move).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    unmount();
  });

  it('explains a failed move, shows the app in Finder, and tries again', async () => {
    const connection = await quietConnection();
    connection.scenarios.appUpdate('moveFails');
    const reveal = vi.spyOn(connection.host, 'revealInFinder');
    const { user, unmount } = renderWithProviders(<OpenDialog />, { connection });
    await user.click(await screen.findByRole('button', { name: 'open' }));
    const dialog = await screen.findByRole('alertdialog', { name: TITLE });

    await user.click(within(dialog).getByRole('button', { name: '移動並重新開啟' }));
    expect(
      await within(dialog).findByText('無法把 Claude Manager 移到「應用程式」資料夾'),
    ).toBeInTheDocument();
    // Copying failed before anything stopped.
    expect(dialog).toHaveTextContent('3 個執行中的帳號會停止');
    const finder = within(dialog).getByRole('button', { name: '在 Finder 中顯示' });
    expect(finder).toHaveAttribute('data-variant', 'primary');
    await user.click(finder);
    expect(reveal).toHaveBeenCalledWith(MOCK_DOWNLOADED_APP);

    const retry = within(dialog).getByRole('button', { name: '移動並重新開啟' });
    expect(retry).toBeEnabled();
    expect(retry).toHaveAttribute('data-variant', 'secondary');
    await user.click(retry);
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(await connection.host.appLocation()).toMatchObject({ isWritable: true });
    unmount();
  });

  it('says nothing about accounts when none run', async () => {
    const connection = await quietConnection();
    connection.scenarios.appUpdate('readOnlyLocation');
    await connection.client.call('instance.stopAll', { force: true });
    const { user, unmount } = renderWithProviders(<OpenDialog />, { connection });
    await user.click(await screen.findByRole('button', { name: 'open' }));
    const dialog = await screen.findByRole('alertdialog', { name: TITLE });
    expect(dialog).not.toHaveTextContent('執行中的帳號');
    unmount();
  });
});
