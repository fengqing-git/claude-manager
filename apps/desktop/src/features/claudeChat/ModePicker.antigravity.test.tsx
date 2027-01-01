// Full access is asked about in each agent's own words: Codex refuses `rm -rf` by itself, and
// nothing does so in a conversation with Antigravity.
import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { PermissionModeId } from '@/gen/proto';
import type { ChatHost, Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from './chatStore';
import { forgetChat } from './chatTabs';
import { ModePicker } from './ModePicker';
import { forgetFolderPrefs } from './prefs/folderPrefs';
import { startDaemonTab } from './viewer/daemonStart';
import { FakeChatClient, freshHost } from './viewer/daemonTestKit';
import { chatRef, DaemonLog, INSTANCE } from './viewer/fixtures/daemonLog';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

let tabId = '';

async function openWith(
  provider: Provider,
  modes: PermissionModeId[] = ['default', 'acceptEdits', 'plan', 'bypass'],
): Promise<void> {
  useChatStore.setState({ chats: {}, viewers: {} });
  const fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.command', () => ({ outcome: 'done' }));
  const host: ChatHost = { ...freshHost('h1', INSTANCE), provider };
  const { openTab, updateTab } = useTerminalStore.getState();
  tabId = openTab(4, 'claude', '/work', { chat: true, provider });
  await startDaemonTab(tabId, fake as never, host, {});
  updateTab(tabId, { phase: 'ready' });
  const log = new DaemonLog();
  log.setControls({ mode: 'default', modes });
  act(() => {
    fake.watch.watching('main:tab').push('opened', log.opened());
  });
}

/** The words of the question that full access is asked about with. */
async function asked(): Promise<string> {
  const { user } = renderWithProviders(<ModePicker tabId={tabId} isOpen onOpenChange={() => {}} />);
  await user.click(await screen.findByRole('menuitemradio', { name: /^完整訪問權限/ }));
  return (await screen.findByRole('alertdialog')).textContent ?? '';
}

afterEach(() => {
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
  forgetFolderPrefs();
});

describe('full access in a conversation with Antigravity', () => {
  beforeEach(() => openWith('antigravity'));

  it('names nobody else, and promises no refusal that it does not make', async () => {
    const words = await asked();
    expect(words).toContain('Antigravity');
    expect(words).not.toContain('Codex');
    expect(words).not.toContain('rm -rf');
  });
});

describe('the modes of a conversation with Antigravity', () => {
  const listed = async () => {
    renderWithProviders(<ModePicker tabId={tabId} isOpen onOpenChange={() => {}} />);
    return (await screen.findAllByRole('menuitemradio')).map(({ textContent }) => textContent);
  };

  it('has the one that decides by itself where it is offered, with what it does there', async () => {
    await openWith('antigravity', ['default', 'acceptEdits', 'plan', 'auto', 'bypass']);
    const modes = await listed();
    expect(modes).toHaveLength(5);
    expect(modes[3]).toContain('自動改檔案不詢問，指令由 Antigravity 判斷要不要詢問');
  });

  it('says that plan mode leaves out the MCP tools the person allows', async () => {
    await openWith('antigravity');
    expect((await listed())[2]).toBe('規劃模式只研究並提出計畫，不修改檔案；你允許的 MCP 工具除外');
  });

  it.each([
    ['claude', '規劃模式只研究並提出計畫，不修改檔案'],
    ['codex', '規劃模式先給計畫，你同意了才動手'],
  ] as const)('leaves what %s does in it as it was', async (provider, words) => {
    await openWith(provider);
    expect((await listed())[2]).toBe(words);
  });

  it('has none where it is not', async () => {
    await openWith('antigravity');
    const modes = await listed();
    expect(modes).toHaveLength(4);
    expect(modes.some((words) => words?.startsWith('自動改檔案'))).toBe(false);
  });
});

describe('full access in a conversation with Codex', () => {
  beforeEach(() => openWith('codex'));

  it('is asked about as before', async () => {
    const words = await asked();
    expect(words).toContain('Codex 可以不經確認就修改檔案');
    expect(words).toContain('rm -rf');
  });
});
