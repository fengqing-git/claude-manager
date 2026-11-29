import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { type DialogsContextValue, useDialogs } from '@/app/dialogs';
import { getUiPreferences } from '@/app/uiPreferences';
import { NewTabMenu } from '@/features/terminal/NewTabMenu';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { DaemonError } from '@/ipc/errors';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { OverviewPage } from '../OverviewPage';
import { liveTab, resetStartChoice, shellWith } from './startChoiceTestKit';

afterEach(resetStartChoice);

const PERSONAL_SLOT = 2;
const tabsOf = (slot: number) => useTerminalStore.getState().order[slot] ?? [];

async function newConversation(user: { click: (element: Element) => Promise<void> }) {
  await user.click(await screen.findByRole('button', { name: '新增對話或 Shell' }));
  await user.click(await screen.findByRole('menuitem', { name: /^新增 Claude 對話(?!（)/ }));
}

describe('a conversation beside an open 桌面版', () => {
  it('asks first, and opens it only when the person keeps both', async () => {
    const { bridge, connection, send } = shellWith();
    const { user, unmount } = renderWithProviders(
      <NewTabMenu view={sampleInstance('personal')} />,
      { connection },
    );
    await screen.findByRole('button', { name: '新增對話或 Shell' });
    await send({ instance: ids.personal, phase: 'running' });

    await newConversation(user);
    let reminder = await screen.findByRole('alertdialog', { name: '桌面版正在使用中' });
    // Closing 桌面版 first is the suggestion: first, and where the keyboard starts.
    const buttons = within(reminder).getAllByRole('button');
    expect(buttons.map((button) => button.textContent)).toEqual([
      '先關掉桌面版',
      '仍要同時開',
      '取消',
    ]);
    expect(buttons[0]).toHaveAttribute('data-variant', 'primary');
    expect(buttons[0]).toHaveFocus();
    expect(reminder).toHaveTextContent(
      'Personal 的桌面版還開著，在這裡開對話或 Shell 會讓兩邊同時執行，沙箱要多用一些記憶體和 CPU。',
    );
    await user.click(within(reminder).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(tabsOf(PERSONAL_SLOT)).toHaveLength(0);

    await newConversation(user);
    reminder = await screen.findByRole('alertdialog', { name: '桌面版正在使用中' });
    await user.click(within(reminder).getByRole('button', { name: '仍要同時開' }));
    await waitFor(() => expect(tabsOf(PERSONAL_SLOT)).toHaveLength(1));
    // Nothing is closed unless the person says so: 桌面版 stays as it was.
    expect(bridge.close).not.toHaveBeenCalled();
    expect(getUiPreferences().bothSidesReminderOff).toEqual({});
    unmount();
  });

  it('closes 桌面版 first when asked, waiting with the person, then opens the conversation', async () => {
    const { bridge, connection, send } = shellWith();
    let finish = () => {};
    bridge.close.mockImplementationOnce(
      (instance: string) =>
        new Promise<void>((resolve) => {
          finish = () => {
            void send({ instance, phase: 'closed' });
            resolve();
          };
        }),
    );
    const { user, unmount } = renderWithProviders(
      <NewTabMenu view={sampleInstance('personal')} />,
      { connection },
    );
    await screen.findByRole('button', { name: '新增對話或 Shell' });
    await send({ instance: ids.personal, phase: 'running' });
    await newConversation(user);
    const reminder = await screen.findByRole('alertdialog', { name: '桌面版正在使用中' });
    const closeFirst = within(reminder).getByRole('button', { name: '先關掉桌面版' });
    await user.click(closeFirst);

    expect(bridge.close).toHaveBeenCalledWith(ids.personal);
    expect(closeFirst).toHaveAttribute('data-pending');
    expect(within(reminder).getByRole('button', { name: '仍要同時開' })).toBeDisabled();
    expect(within(reminder).getByRole('button', { name: '取消' })).toBeDisabled();
    // Esc waits too: 桌面版 is already on its way out.
    await user.keyboard('{Escape}');
    expect(screen.getByRole('alertdialog')).toBeVisible();
    expect(tabsOf(PERSONAL_SLOT)).toHaveLength(0);

    await act(async () => finish());
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    await waitFor(() => expect(tabsOf(PERSONAL_SLOT)).toHaveLength(1));
    unmount();
  });

  it('leaves alone a dialog that took its place while 桌面版 closed', async () => {
    const { bridge, connection, send } = shellWith();
    let finish = () => {};
    bridge.close.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    let dialogs: DialogsContextValue | null = null;
    function Grab() {
      dialogs = useDialogs();
      return null;
    }
    const { user, unmount } = renderWithProviders(
      <>
        <Grab />
        <NewTabMenu view={sampleInstance('personal')} />
      </>,
      { connection },
    );
    await screen.findByRole('button', { name: '新增對話或 Shell' });
    await send({ instance: ids.personal, phase: 'running' });
    await newConversation(user);
    const reminder = await screen.findByRole('alertdialog', { name: '桌面版正在使用中' });
    await user.click(within(reminder).getByRole('button', { name: '先關掉桌面版' }));
    act(() => dialogs?.open({ kind: 'startChoice', instanceId: ids.research }));
    const chooser = await screen.findByRole('dialog', { name: '啟動 Research' });

    await act(async () => finish());
    expect(chooser).toBeVisible();
    expect(tabsOf(PERSONAL_SLOT)).toHaveLength(0);
    unmount();
  });

  it('says why 桌面版 did not close, opens nothing, and lets the person try again', async () => {
    const { bridge, connection, send } = shellWith();
    bridge.close.mockRejectedValueOnce(
      new DaemonError({ code: 'busy', message: 'Claude Desktop is still closing in this account' }),
    );
    const { user, unmount } = renderWithProviders(
      <NewTabMenu view={sampleInstance('personal')} />,
      { connection },
    );
    await screen.findByRole('button', { name: '新增對話或 Shell' });
    await send({ instance: ids.personal, phase: 'running' });
    await newConversation(user);
    const reminder = await screen.findByRole('alertdialog', { name: '桌面版正在使用中' });
    await user.click(within(reminder).getByRole('button', { name: '先關掉桌面版' }));

    const alert = await within(reminder).findByRole('alert');
    expect(alert).toHaveTextContent('無法關掉 Personal 的桌面版');
    expect(alert).toHaveTextContent('桌面版還在結束，請稍等一下再試一次。');
    expect(tabsOf(PERSONAL_SLOT)).toHaveLength(0);
    const again = within(reminder).getByRole('button', { name: '先關掉桌面版' });
    expect(again).not.toHaveAttribute('data-pending');

    await user.click(again);
    await waitFor(() => expect(tabsOf(PERSONAL_SLOT)).toHaveLength(1));
    expect(bridge.close).toHaveBeenCalledTimes(2);
    unmount();
  });

  it('asks no more for the account once told so', async () => {
    const { connection, send } = shellWith();
    const { user, unmount } = renderWithProviders(
      <NewTabMenu view={sampleInstance('personal')} />,
      { connection },
    );
    await screen.findByRole('button', { name: '新增對話或 Shell' });
    await send({ instance: ids.personal, phase: 'running' });
    await newConversation(user);
    const reminder = await screen.findByRole('alertdialog', { name: '桌面版正在使用中' });
    await user.click(within(reminder).getByRole('checkbox', { name: '這個帳號不再提醒' }));
    await user.click(within(reminder).getByRole('button', { name: '仍要同時開' }));
    await waitFor(() => expect(tabsOf(PERSONAL_SLOT)).toHaveLength(1));
    expect(getUiPreferences().bothSidesReminderOff).toEqual({ [ids.personal]: true });

    useTerminalStore.getState().closeAll();
    await newConversation(user);
    await waitFor(() => expect(tabsOf(PERSONAL_SLOT)).toHaveLength(1));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });

  it('says nothing once a conversation already runs beside it, or when 桌面版 is closed', async () => {
    const { connection, send } = shellWith();
    const { user, unmount } = renderWithProviders(
      <NewTabMenu view={sampleInstance('personal')} />,
      { connection },
    );
    await newConversation(user);
    await waitFor(() => expect(tabsOf(PERSONAL_SLOT)).toHaveLength(1));

    await send({ instance: ids.personal, phase: 'running' });
    useTerminalStore.getState().closeAll();
    liveTab(PERSONAL_SLOT);
    await newConversation(user);
    await waitFor(() => expect(tabsOf(PERSONAL_SLOT)).toHaveLength(2));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });
});

describe('桌面版 while conversations are open here', () => {
  it('asks first and never closes them', async () => {
    const { bridge, connection } = shellWith();
    const tab = liveTab(PERSONAL_SLOT);
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    const button = await screen.findByRole('button', { name: '開啟 Personal 的桌面版' });

    await user.click(button);
    let reminder = await screen.findByRole('alertdialog', { name: '終端機版正在使用中' });
    expect(reminder).toHaveTextContent('開著的對話不會被關掉。');
    expect(
      within(reminder)
        .getAllByRole('button')
        .map((item) => item.textContent),
    ).toEqual(['取消', '仍要開桌面版']);
    await user.click(within(reminder).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(bridge.open).not.toHaveBeenCalled();

    await user.click(button);
    reminder = await screen.findByRole('alertdialog', { name: '終端機版正在使用中' });
    await user.click(within(reminder).getByRole('button', { name: '仍要開桌面版' }));
    await waitFor(() => expect(bridge.open).toHaveBeenCalledWith(ids.personal));
    expect(tabsOf(PERSONAL_SLOT)).toEqual([tab]);
    unmount();
  });

  it('brings 桌面版 forward without asking once it is already open', async () => {
    const { bridge, connection, send } = shellWith();
    liveTab(PERSONAL_SLOT);
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    const button = await screen.findByRole('button', { name: '開啟 Personal 的桌面版' });
    await send({ instance: ids.personal, phase: 'running' });
    await user.click(button);
    await waitFor(() => expect(bridge.open).toHaveBeenCalledWith(ids.personal));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });

  it('asks nothing of an account told not to', async () => {
    const { bridge, connection } = shellWith();
    liveTab(PERSONAL_SLOT);
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    const button = await screen.findByRole('button', { name: '開啟 Personal 的桌面版' });
    await user.click(button);
    const reminder = await screen.findByRole('alertdialog', { name: '終端機版正在使用中' });
    await user.click(within(reminder).getByRole('checkbox', { name: '這個帳號不再提醒' }));
    await user.click(within(reminder).getByRole('button', { name: '仍要開桌面版' }));
    await waitFor(() => expect(bridge.open).toHaveBeenCalledTimes(1));
    expect(getUiPreferences().bothSidesReminderOff).toEqual({ [ids.personal]: true });
    unmount();
  });
});

describe('a helper from before an update', () => {
  it('says how to quit it when it went away without closing 桌面版', async () => {
    const { bridge, connection, send } = shellWith();
    bridge.close.mockRejectedValueOnce(
      new DaemonError({
        code: 'disconnected',
        message: 'the desktop helper went away without closing Claude Desktop',
        params: { reason: 'desktop_helper_left' },
      }),
    );
    const { user, unmount } = renderWithProviders(
      <NewTabMenu view={sampleInstance('personal')} />,
      { connection },
    );
    await screen.findByRole('button', { name: '新增對話或 Shell' });
    await send({ instance: ids.personal, phase: 'running' });
    await newConversation(user);
    const reminder = await screen.findByRole('alertdialog', { name: '桌面版正在使用中' });
    await user.click(within(reminder).getByRole('button', { name: '先關掉桌面版' }));
    const alert = await within(reminder).findByRole('alert');
    expect(alert).toHaveTextContent('無法關掉 Personal 的桌面版');
    expect(alert).toHaveTextContent('請在 Dock 上的 Claude 圖示按右鍵選「結束」，再試一次。');
    expect(tabsOf(PERSONAL_SLOT)).toHaveLength(0);
    unmount();
  });
});
