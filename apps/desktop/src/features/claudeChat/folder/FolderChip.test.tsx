import { act, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { announce } from '@/ui/LiveRegion';
import { toastQueue } from '@/ui/Toast';
import { peekHandover } from '../branch/handover';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { addItems, patchChat, showChat } from '../chatTestKit';
import { type FooterPanel, PromptFooter } from '../PromptFooter';
import { useWorktreeStore } from '../worktree/worktreeStore';
import { moveToFolder } from './folderMove';

vi.mock('@/features/terminal/tabActions', async (original) => {
  const { useTerminalStore: store } = await import('@/features/terminal/terminalStore');
  return {
    ...(await original<typeof import('@/features/terminal/tabActions')>()),
    closeTab: vi.fn((id: string) => store.getState().closeTab(id)),
  };
});
vi.mock('@/ui/LiveRegion', () => ({ announce: vi.fn() }));
vi.mock('../chatActions', () => ({
  refreshContext: vi.fn(),
  refreshUsage: vi.fn(),
}));
vi.mock('../modeControl', () => ({ switchMode: vi.fn(), syncMode: vi.fn() }));
vi.mock('../ultracodeControl', () => ({ switchUltracode: vi.fn() }));

const TAB = 'tab';
const SLOT = sampleInstance('work').instance.slot;
const APP = '/Users/me/Developer/app';
const WEBSITE = '/Users/me/Developer/website';
const DRAFT = { text: 'Fix the login timeout', images: [], files: [] };

function terminalTab(change: Partial<TerminalTab> = {}): TerminalTab {
  return {
    id: TAB,
    slot: SLOT,
    kind: 'claude',
    cwd: APP,
    chat: true,
    title: 'app',
    phase: 'ready',
    exitCode: null,
    endedByStop: false,
    error: null,
    ...change,
  };
}

function Row() {
  const [panel, setPanel] = useState<FooterPanel>(null);
  return (
    <PromptFooter tabId={TAB} panel={panel} onPanelChange={setPanel} readDraft={() => DRAFT} />
  );
}

async function row(options: Parameters<typeof renderWithProviders>[1] = {}) {
  const rendered = renderWithProviders(<Row />, options);
  await screen.findByRole('button', { name: /^用量/ });
  return rendered;
}

/** The chip once the account is known: a menu while the conversation can still move. */
const chip = () => screen.findByRole('button', { name: '資料夾：~/Developer/app' });

async function openMenu(user: Awaited<ReturnType<typeof row>>['user']) {
  await user.click(await chip());
  const menu = await screen.findByRole('menu');
  expect(menu).toHaveAttribute('aria-label', '換資料夾');
  return menu;
}

function sayHello() {
  act(() => addItems(TAB, { kind: 'user', id: 'user-1', text: 'hello', images: [] }));
}

beforeEach(() => {
  vi.clearAllMocks();
  useTerminalStore.setState({
    tabs: { [TAB]: terminalTab() },
    order: { [SLOT]: ['tab-before', TAB, 'tab-after'] },
    active: { [SLOT]: TAB },
    // Notes is not this account's to open.
    recentFolders: [APP, '/Users/me/Documents/notes', WEBSITE],
  });
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat' } } });
});

afterEach(() => {
  toastQueue.clear();
  useTerminalStore.setState({ tabs: {}, order: {}, active: {}, recentFolders: [] });
  useChatStore.setState({ chats: {} });
  useWorktreeStore.setState({ tabs: {} });
});

describe('the folder chip before the first message', () => {
  it('names the folder, and offers this computer, the folders this account can open and a way to choose one', async () => {
    const { user } = await row();
    expect(await chip()).toHaveTextContent('app');
    // A project can start in a worktree; "This computer" below cannot.
    expect(screen.getByRole('checkbox', { name: 'Worktree', hidden: true })).toBeInTheDocument();
    const menu = await openMenu(user);
    const items = within(menu).getAllByRole('menuitemradio');
    expect(items.map((item) => item.textContent)).toEqual([
      '這臺電腦不用選資料夾，適合排查問題等小任務',
      'app~/Developer',
      'website~/Developer',
    ]);
    expect(items[0]).toHaveAttribute('aria-checked', 'false');
    expect(items[1]).toHaveAttribute('aria-checked', 'true');
    expect(within(menu).getByRole('menuitem', { name: '選擇資料夾…' })).toBeInTheDocument();
  });

  it('moves a new conversation to this computer, made for the account on first use', async () => {
    useChatStore.setState({
      chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat' } },
    });
    const { user } = await row();
    const menu = await openMenu(user);
    await user.click(within(menu).getByRole('menuitemradio', { name: /^這臺電腦/ }));
    await waitFor(() => expect(useTerminalStore.getState().tabs[TAB]).toBeUndefined());
    const [opened] = Object.values(useTerminalStore.getState().tabs).filter(
      (tab) => tab.id !== 'tab-before' && tab.id !== 'tab-after',
    );
    expect(opened?.cwd).toMatch(/\/Claude Manager\/Work$/);
  });

  it('takes the mode the tab was opened in along while the CLI’s own is not known', async () => {
    useTerminalStore.setState({ tabs: { [TAB]: terminalTab({ mode: 'auto' }) } });
    useChatStore.setState({
      chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', isModeKnown: false } },
    });
    const { user } = await row();
    const menu = await openMenu(user);
    await user.click(within(menu).getByRole('menuitemradio', { name: /website/ }));
    const [opened] = Object.values(useTerminalStore.getState().tabs);
    expect(opened).toMatchObject({ cwd: WEBSITE, mode: 'auto' });
  });

  it('takes no mode along that only the account’s settings start Claude in', async () => {
    useChatStore.setState({
      chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', mode: 'dontAsk' } },
    });
    const { user } = await row();
    const menu = await openMenu(user);
    await user.click(within(menu).getByRole('menuitemradio', { name: /website/ }));
    const [opened] = Object.values(useTerminalStore.getState().tabs);
    expect(opened?.cwd).toBe(WEBSITE);
    expect(opened?.mode).toBeUndefined();
  });

  it('takes the mode a switch is on its way to along', async () => {
    useChatStore.setState({
      chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', switchingMode: 'plan' } },
    });
    const { user } = await row();
    const menu = await openMenu(user);
    await user.click(within(menu).getByRole('menuitemradio', { name: /website/ }));
    const [opened] = Object.values(useTerminalStore.getState().tabs);
    expect(opened).toMatchObject({ cwd: WEBSITE, mode: 'plan' });
  });

  it('moves the conversation to a recent folder, right after this tab, with what it had', async () => {
    useChatStore.setState({
      chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', mode: 'plan' } },
    });
    act(() =>
      useWorktreeStore.getState().update(TAB, (worktrees) => ({
        ...worktrees,
        isOn: true,
        name: 'fix-login',
      })),
    );
    const { user } = await row();
    const menu = await openMenu(user);
    await user.click(within(menu).getByRole('menuitemradio', { name: /website/ }));

    const { tabs, order, active } = useTerminalStore.getState();
    expect(tabs[TAB]).toBeUndefined();
    const [opened] = Object.values(tabs);
    expect(opened).toMatchObject({ kind: 'claude', cwd: WEBSITE, chat: true, mode: 'plan' });
    expect(order[SLOT]).toEqual(['tab-before', opened?.id, 'tab-after']);
    expect(active[SLOT]).toBe(opened?.id);
    expect(peekHandover(opened?.id ?? '')).toMatchObject({ text: DRAFT.text });
    expect(useWorktreeStore.getState().tabs[opened?.id ?? '']).toMatchObject({
      isOn: true,
      name: 'fix-login',
    });
    expect(announce).toHaveBeenCalledWith('這段對話改在「website」進行');
  });

  it('stays where it is when the folder it is in is picked', async () => {
    const { user } = await row();
    const menu = await openMenu(user);
    await user.click(within(menu).getByRole('menuitemradio', { name: /^app/ }));
    expect(useTerminalStore.getState().tabs[TAB]).toBeDefined();
    expect(Object.keys(useTerminalStore.getState().tabs)).toEqual([TAB]);
  });

  it('moves to a folder the person chooses, shared with the account first', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const chosen = '/Users/me/Developer/mobile-app';
    vi.spyOn(connection.host, 'pickFolder').mockResolvedValue(chosen);
    const { user } = await row({ connection });
    const menu = await openMenu(user);
    await user.click(within(menu).getByRole('menuitem', { name: '選擇資料夾…' }));

    expect(await screen.findByText('已共用「mobile-app」給 Work。')).toBeInTheDocument();
    await waitFor(() => expect(useTerminalStore.getState().tabs[TAB]).toBeUndefined());
    expect(Object.values(useTerminalStore.getState().tabs)[0]).toMatchObject({ cwd: chosen });
  });

  it('stays where it is when no folder was chosen', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const pick = vi.spyOn(connection.host, 'pickFolder').mockResolvedValue(null);
    const { user } = await row({ connection });
    const menu = await openMenu(user);
    await user.click(within(menu).getByRole('menuitem', { name: '選擇資料夾…' }));
    await waitFor(() => expect(pick).toHaveBeenCalled());
    expect(Object.keys(useTerminalStore.getState().tabs)).toEqual([TAB]);
  });
});

describe('the folder chip once something was said', () => {
  it('only says where the conversation runs, the whole path in its tooltip', async () => {
    showChat(TAB, { cli: '2.1.325', model: 'claude-opus-5-5', effort: 'high' });
    sayHello();
    const { user } = await row();
    const label = screen.getByRole('img', { name: '資料夾：~/Developer/app' });
    expect(label).toHaveTextContent('app');
    expect(screen.queryByRole('button', { name: /^資料夾/ })).toBeNull();

    await user.tab();
    act(() => label.focus());
    expect(await screen.findByRole('tooltip')).toHaveTextContent('~/Developer/app');
    await user.click(label);
    expect(screen.queryByRole('menu')).toBeNull();
  });

  it('cannot move while the first message waits to go in: it would end with the tab', async () => {
    const message = { id: 'q1', text: 'fix the login', images: [], state: 'waiting' as const };
    await row();
    await chip();
    act(() => patchChat(TAB, { waiting: [message] }));
    expect(screen.getByRole('img', { name: '資料夾：~/Developer/app' })).toBeInTheDocument();
    expect(moveToFolder(TAB, WEBSITE, null)).toBe(false);
    expect(useTerminalStore.getState().tabs[TAB]).toBeDefined();
  });

  it('cannot move a resumed conversation', async () => {
    useTerminalStore.setState({ tabs: { [TAB]: terminalTab({ resume: 'session-1' }) } });
    await row();
    expect(screen.getByRole('img', { name: '資料夾：~/Developer/app' })).toBeInTheDocument();
  });
});

describe('a conversation on this computer', () => {
  it('names it so, and offers no worktree: there is no project to make one of', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const folder = await connection.client.call('folder.workspace', {
      instance: sampleInstance('work').instance.id,
    });
    useTerminalStore.setState((state) => ({
      tabs: { [TAB]: terminalTab({ cwd: folder.path, title: 'Work' }) },
      order: state.order,
    }));
    await row({ connection });
    expect(await screen.findByRole('button', { name: '這臺電腦' })).toHaveTextContent('這臺電腦');
    expect(screen.queryByRole('checkbox', { name: 'Worktree', hidden: true })).toBeNull();
  });
});
