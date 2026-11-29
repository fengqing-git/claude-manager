import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { SHORTCUTS, triggerShortcut } from '@/app/shortcuts';
import { getUiPreferences } from '@/app/uiPreferences';
import { resetStartChoice, shellWith } from '@/features/accounts/startChoice/startChoiceTestKit';
import { rememberStartChosen } from '@/features/accounts/startChoice/startMemory';
import { useAccountActions } from '@/features/accounts/useAccountActions';
import { NewTabMenu } from '@/features/terminal/NewTabMenu';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { InstanceView } from '@/ipc/types';
import { ids, pretendPlatform, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useOpenTab } from './useOpenTab';
import { useWorkspaceShortcuts } from './useWorkspaceShortcuts';
import { WorkspaceEmpty } from './WorkspaceEmpty';

beforeEach(() => pretendPlatform('mac'));
afterEach(resetStartChoice);

const TIP = '一次用一邊就好：兩邊同時開，沙箱要分出更多記憶體和 CPU，跑起來就沒那麼順。';
const tabsOf = (slot: number) => useTerminalStore.getState().order[slot] ?? [];

/** The account's card as the workspace has it: its ＋ menu, its keys and its empty area. */
function Workspace({ view }: { view: InstanceView }) {
  const actions = useAccountActions(view);
  const tabs = useOpenTab(view);
  useWorkspaceShortcuts({ view, actions, tabs, openFind: () => {} });
  return (
    <>
      <NewTabMenu view={view} />
      <WorkspaceEmpty view={view} />
    </>
  );
}

async function newConversation(user: { click: (element: Element) => Promise<void> }) {
  await user.click(await screen.findByRole('button', { name: '新增對話或 Shell' }));
  await user.click(await screen.findByRole('menuitem', { name: /^新增 Claude 對話(?!（)/ }));
}

async function keepBoth(user: { click: (element: Element) => Promise<void> }) {
  await user.click(screen.getByRole('button', { name: '改用終端機版' }));
  const dialog = await screen.findByRole('alertdialog', { name: '改用終端機版？' });
  await user.click(within(dialog).getByRole('button', { name: '仍要同時開' }));
  await screen.findByRole('heading', { name: '沒有開啟的對話' });
}

async function renderUsedFromDesktop(phase: 'running' | 'installing' = 'running') {
  const shell = shellWith();
  const rendered = renderWithProviders(<Workspace view={sampleInstance('personal')} />, {
    connection: shell.connection,
  });
  await screen.findByRole('heading', { name: '沒有開啟的對話' });
  await shell.send(
    phase === 'running'
      ? { instance: ids.personal, phase }
      : { instance: ids.personal, phase, received: 42_000_000, total: 184_000_000 },
  );
  return { ...shell, ...rendered };
}

describe('the workspace of an account used from 桌面版', () => {
  it('says so, and brings its windows back', async () => {
    const { bridge, user, unmount } = await renderUsedFromDesktop();
    expect(screen.getByRole('heading', { name: '正在使用桌面版' })).toBeVisible();
    expect(screen.getByRole('status')).toHaveTextContent('Personal 的桌面版開在自己的視窗裡');
    expect(screen.queryByRole('button', { name: '新增 Claude 對話' })).toBeNull();

    await user.click(screen.getByRole('button', { name: '回到桌面版' }));
    expect(bridge.open).toHaveBeenCalledWith(ids.personal);
    unmount();
  });

  it('shows how far 桌面版 is while it installs, announcing only its phase', async () => {
    const { unmount } = await renderUsedFromDesktop('installing');
    const status = screen.getByRole('status');
    expect(status).toHaveTextContent(/^正在安裝桌面版$/);
    expect(status.parentElement).toHaveTextContent('正在安裝桌面版·42 MB／184 MB');
    expect(screen.getByRole('button', { name: '回到桌面版' })).toHaveAttribute('data-pending');
    unmount();
  });

  it('turns to 終端機版 by closing 桌面版 first, the suggested way', async () => {
    const { bridge, user, unmount } = await renderUsedFromDesktop();
    await user.click(screen.getByRole('button', { name: '改用終端機版' }));
    const dialog = await screen.findByRole('alertdialog', { name: '改用終端機版？' });
    expect(dialog).toHaveTextContent(
      'Personal 的桌面版還開著。先關掉它，沙箱的記憶體和 CPU 就都留給終端機版。',
    );
    expect(dialog).not.toHaveTextContent('⌘Q');
    const buttons = within(dialog).getAllByRole('button');
    expect(buttons.map((button) => button.textContent)).toEqual([
      '關掉桌面版，改用終端機版',
      '仍要同時開',
      '取消',
    ]);
    expect(buttons[0]).toHaveFocus();
    await user.click(buttons[0] as HTMLElement);

    expect(bridge.close).toHaveBeenCalledWith(ids.personal);
    const create = await screen.findByRole('button', { name: '新增 Claude 對話' });
    expect(screen.queryByRole('heading', { name: '正在使用桌面版' })).toBeNull();
    expect(screen.queryByRole('alertdialog')).toBeNull();
    await user.click(create);
    await waitFor(() => expect(tabsOf(2)).toHaveLength(1));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });

  it('can keep both, then opens a conversation without asking again', async () => {
    const { bridge, user, unmount } = await renderUsedFromDesktop();
    await user.click(screen.getByRole('button', { name: '改用終端機版' }));
    const dialog = await screen.findByRole('alertdialog', { name: '改用終端機版？' });
    await user.click(within(dialog).getByRole('button', { name: '仍要同時開' }));

    const create = await screen.findByRole('button', { name: '新增 Claude 對話' });
    await user.click(create);
    await waitFor(() => expect(tabsOf(2)).toHaveLength(1));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(bridge.close).not.toHaveBeenCalled();
    expect(bridge.open).not.toHaveBeenCalled();
    unmount();
  });

  it('keeps both everywhere once chosen: ⌘T and the ＋ menu open without asking', async () => {
    const { user, unmount } = await renderUsedFromDesktop();
    await keepBoth(user);
    await waitFor(() => expect(triggerShortcut(SHORTCUTS.claudeTab)).toBe(true));
    await waitFor(() => expect(tabsOf(2)).toHaveLength(1));
    expect(screen.queryByRole('alertdialog')).toBeNull();

    // With every tab closed again the workspace stays on 終端機版, and asks nothing.
    act(() => useTerminalStore.getState().closeAll());
    expect(screen.getByRole('heading', { name: '沒有開啟的對話' })).toBeVisible();
    await newConversation(user);
    await waitFor(() => expect(tabsOf(2)).toHaveLength(1));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });

  it('forgets keeping both once 桌面版 closes: opened again, it says so and asks again', async () => {
    const { send, user, unmount } = await renderUsedFromDesktop();
    await keepBoth(user);
    await send({ instance: ids.personal, phase: 'closed' });
    await send({ instance: ids.personal, phase: 'running' });
    expect(await screen.findByRole('heading', { name: '正在使用桌面版' })).toBeVisible();
    await newConversation(user);
    expect(await screen.findByRole('alertdialog', { name: '桌面版正在使用中' })).toBeVisible();
    expect(tabsOf(2)).toHaveLength(0);
    unmount();
  });

  it('says why 桌面版 did not open, with a way to try again', async () => {
    const { bridge, send, user, unmount } = await renderUsedFromDesktop();
    await send({
      instance: ids.personal,
      phase: 'failed',
      error: { code: 'desktop_install_failed', message: 'apt-get exited with 100' },
    });
    expect(screen.queryByRole('heading', { name: '正在使用桌面版' })).toBeNull();
    expect(await screen.findByText('無法開啟 Personal 的桌面版')).toBeVisible();
    await user.click(screen.getByRole('button', { name: '重試' }));
    expect(bridge.open).toHaveBeenCalledWith(ids.personal);
    unmount();
  });

  it('keeps the 桌面版 state when the person cancels', async () => {
    const { user, unmount } = await renderUsedFromDesktop();
    await user.click(screen.getByRole('button', { name: '改用終端機版' }));
    const dialog = await screen.findByRole('alertdialog', { name: '改用終端機版？' });
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(screen.getByRole('heading', { name: '正在使用桌面版' })).toBeVisible();
    unmount();
  });
});

describe('the tip on one side at a time', () => {
  it('comes with the 桌面版 state after a start through the choice, until closed for good', async () => {
    rememberStartChosen(ids.personal);
    const { user, unmount } = await renderUsedFromDesktop();
    const tip = screen.getByRole('note');
    expect(tip).toHaveTextContent(TIP);
    await user.click(within(tip).getByRole('button', { name: '知道了' }));
    expect(screen.queryByRole('note')).toBeNull();
    expect(getUiPreferences().oneSideTipDismissed).toBe(true);
    unmount();
  });

  it('stays away from a 桌面版 opened without the choice', async () => {
    const { unmount } = await renderUsedFromDesktop();
    expect(screen.getByRole('heading', { name: '正在使用桌面版' })).toBeVisible();
    expect(screen.queryByRole('note')).toBeNull();
    unmount();
  });

  it('comes after a start on 終端機版, and not on any empty workspace', async () => {
    const { connection } = shellWith();
    const { unmount } = renderWithProviders(<WorkspaceEmpty view={sampleInstance('personal')} />, {
      connection,
    });
    await screen.findByRole('heading', { name: '沒有開啟的對話' });
    expect(screen.queryByRole('note')).toBeNull();
    rememberStartChosen(ids.personal);
    expect(await screen.findByRole('note')).toHaveTextContent(TIP);
    unmount();
  });
});
