import { act, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { ChatView } from './ChatView';
import type { ChatItem } from './chatModel';
import { addItems, patchChat, setRunning, showChat } from './chatTestKit';
import { useOrgNoticeStore } from './org/orgNoticeStore';
import { EMPTY_ORG_STATUS, type OrgStatus } from './org/orgStatus';
import { updateTasksPanel, useTasksPanelStore } from './tasks/tasksPanelStore';
import { answerRequest } from './viewer/daemonChat';

vi.mock('./viewer/daemonChat', async (original) => ({
  ...(await original<typeof import('./viewer/daemonChat')>()),
  answerRequest: vi.fn(),
}));

const TAB = 'tab';

const org = (patch: Partial<OrgStatus>) =>
  patchChat(TAB, { org: { ...EMPTY_ORG_STATUS, ...patch } });
const said = (text: string): ChatItem => ({ kind: 'user', id: 'user-1', text, images: [] });

async function view() {
  const rendered = renderWithProviders(<ChatView tabId={TAB} folder="app" />);
  const chat = await screen.findByRole('region', { name: 'Claude 對話' });
  return { ...rendered, chat };
}

beforeEach(() => {
  useOrgNoticeStore.setState({ tabs: {} });
  vi.clearAllMocks();
  showChat(TAB);
});
afterEach(() => {
  toastQueue.clear();
  useTasksPanelStore.setState({ tabs: {} });
});

describe('a prompt that went to the terminal', () => {
  it('shows no card, and the turn still waits on the person', async () => {
    const { chat } = await view();
    act(() => {
      setRunning(TAB, true);
      patchChat(TAB, { attention: { reason: 'question', message: 'Which database?' } });
    });
    expect(within(chat).queryByRole('region', { name: 'Claude 在終端機問了一個問題' })).toBeNull();
    expect(within(chat).queryByRole('button', { name: '到終端機回答' })).toBeNull();
    expect(
      within(chat).getByText(/等待你的回應/, { selector: '[aria-hidden]' }),
    ).toBeInTheDocument();
  });
});

describe('an organization that passes the plugin by', () => {
  it('puts no banner above the conversation', async () => {
    org({ isManaged: true });
    const { chat } = await view();
    expect(within(chat).queryByRole('note')).toBeNull();
  });

  it('says nothing either once a prompt was passed by', async () => {
    org({ isManaged: null });
    const { chat } = await view();
    act(() => {
      setRunning(TAB, true);
      org({ isManaged: null, hasSkippedPrompt: true });
      patchChat(TAB, { attention: { reason: 'plan', message: '' } });
    });
    expect(within(chat).queryByRole('note')).toBeNull();
    expect(within(chat).queryByRole('region', { name: 'Claude 在終端機等你確認計畫' })).toBeNull();
  });
});

describe('a plugin folder that was reinstalled', () => {
  it('is mentioned once, however often the view is drawn', async () => {
    org({ marketplace: 'repaired' });
    const first = await view();
    expect(await screen.findByText('外掛目錄的內容被改動過，已重新安裝。')).toBeInTheDocument();
    first.unmount();
    act(() => toastQueue.clear());

    await view();
    expect(screen.queryByText('外掛目錄的內容被改動過，已重新安裝。')).toBeNull();
  });
});

describe('a conversation that starts in a worktree', () => {
  const announce = () =>
    act(() =>
      addItems(TAB, {
        kind: 'worktree',
        id: 'worktree-1',
        change: 'created',
        name: 'fix-login',
        branch: 'worktree-fix-login',
        base: 'fresh',
        defaultBranch: 'main',
      } as ChatItem),
    );

  it('keeps its first page while the worktree is all there is to tell', async () => {
    const { chat } = await view();
    announce();
    expect(within(chat).getByRole('heading', { name: '今天要做什麼？' })).toBeInTheDocument();
    expect(within(chat).queryByRole('log')).toBeNull();
  });

  it('opens the conversation with the worktree’s row once something is said', async () => {
    const { chat } = await view();
    announce();
    act(() => {
      addItems(TAB, said('修正登入逾時'));
      setRunning(TAB, true);
    });
    expect(within(chat).queryByRole('heading', { name: '今天要做什麼？' })).toBeNull();
    const log = within(chat).getByRole('log');
    const row = log.querySelector('.row');
    expect(row).toHaveTextContent('已建立 worktree fix-login · 分支 worktree-fix-login · 從 main');
    expect(
      row?.compareDocumentPosition(within(log).getByText('修正登入逾時')) ??
        Node.DOCUMENT_POSITION_PRECEDING,
    ).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  });

  it('shows the conversation as soon as a turn runs, whatever it holds', async () => {
    const { chat } = await view();
    announce();
    act(() => setRunning(TAB, true));
    expect(within(chat).getByRole('log')).toBeInTheDocument();
  });
});

describe('cards waiting on the person', () => {
  const ask = (id: string, command: string): ChatItem =>
    ({
      kind: 'request',
      id: `request-${id}`,
      request: 'permission',
      tool: 'Bash',
      input: { command },
      canRemember: false,
      state: 'pending',
      summary: '',
      suggestions: [],
    }) as ChatItem;

  it('say where each stands, and Esc anywhere in the view refuses the first', async () => {
    const { chat } = await view();
    act(() => {
      setRunning(TAB, true);
      addItems(TAB, ask('1', 'npm test'), ask('2', 'npm run build'));
    });
    const first = within(chat).getByRole('region', { name: '允許 Bash：npm test？' });
    const second = within(chat).getByRole('region', { name: '允許 Bash：npm run build？' });
    expect(within(first).getByText('第 1 個，共 2 個')).toBeInTheDocument();
    expect(within(second).getByText('第 2 個，共 2 個')).toBeInTheDocument();

    act(() => {
      (document.activeElement as HTMLElement | null)?.blur();
      document.body.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }),
      );
    });
    expect(answerRequest).toHaveBeenCalledWith(TAB, 'request-1', 'deny', undefined);
  });

  it('offer the conversation half of a rewind above the box', async () => {
    const { chat } = await view();
    act(() => {
      addItems(TAB, said('fix it'));
      setRunning(TAB, true);
      patchChat(TAB, { pendingRewind: { promptId: 'p', ref: 'r', text: 'fix it' } });
    });
    const followUp = within(chat).getByRole('region', { name: /接著把對話倒回到「fix it」之前/ });
    const box = within(chat).getByRole('textbox');
    expect(followUp.compareDocumentPosition(box) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });
});

describe('the tasks panel taking the whole chat area', () => {
  it('marks the conversation under it covered, only while it is open and wide', async () => {
    const { chat } = await view();
    const covered = () => chat.querySelector('[data-covered]');
    act(() => updateTasksPanel(TAB, (panel) => ({ ...panel, isOpen: true })));
    expect(covered()).toBeNull();

    act(() => updateTasksPanel(TAB, (panel) => ({ ...panel, isWide: true })));
    expect(covered()).toContainElement(within(chat).getByRole('textbox'));
    expect(covered()).not.toContainElement(
      within(chat).getByRole('complementary', { name: '背景任務' }),
    );

    act(() => updateTasksPanel(TAB, (panel) => ({ ...panel, isOpen: false })));
    expect(covered()).toBeNull();
  });
});
