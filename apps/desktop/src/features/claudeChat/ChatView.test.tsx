import { act, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { ChatView } from './ChatView';
import { INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';
import { useOrgNoticeStore } from './org/orgNoticeStore';
import type { BridgeMessage, ChatEvent } from './protocol';
import { updateTasksPanel, useTasksPanelStore } from './tasks/tasksPanelStore';

const TAB = 'tab';

const receive = (...messages: BridgeMessage[]) =>
  act(() => {
    for (const message of messages) useChatStore.getState().receive(TAB, message);
  });
const event = (event: ChatEvent): BridgeMessage => ({ type: 'event', event });
const hello = (change: Partial<Extract<BridgeMessage, { type: 'hello' }>>): BridgeMessage => ({
  type: 'hello',
  protocol: 2,
  cli: '2.1.325',
  model: null,
  effort: null,
  session: null,
  plugin: '0.1.3',
  tier: 'user',
  managed: null,
  baseRef: null,
  ...change,
});

async function view() {
  const rendered = renderWithProviders(<ChatView tabId={TAB} folder="app" />);
  const chat = await screen.findByRole('region', { name: 'Claude 對話' });
  return { ...rendered, chat };
}

beforeEach(() => {
  useOrgNoticeStore.setState({ tabs: {} });
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat' } } });
});
afterEach(() => {
  toastQueue.clear();
  useTasksPanelStore.setState({ tabs: {} });
});

describe('a prompt that went to the terminal', () => {
  it('shows no card, and the turn still waits on the person', async () => {
    const { chat } = await view();
    receive(
      event({ kind: 'turn_start', turn: 't1' }),
      event({ kind: 'attention', reason: 'question', message: 'Which database?', skipped: false }),
    );
    expect(within(chat).queryByRole('region', { name: 'Claude 在終端機問了一個問題' })).toBeNull();
    expect(within(chat).queryByRole('button', { name: '到終端機回答' })).toBeNull();
    expect(
      within(chat).getByText(/等待你的回應/, { selector: '[aria-hidden]' }),
    ).toBeInTheDocument();
  });
});

describe('an organization that passes the plugin by', () => {
  it('puts no banner above the conversation', async () => {
    receive(hello({ managed: true }));
    const { chat } = await view();
    expect(within(chat).queryByRole('note')).toBeNull();
  });

  it('says nothing either once a prompt was passed by', async () => {
    receive(hello({ managed: null }));
    const { chat } = await view();
    receive(
      event({ kind: 'turn_start', turn: 't1' }),
      event({ kind: 'attention', reason: 'plan', message: '', skipped: true }),
    );
    expect(within(chat).queryByRole('note')).toBeNull();
    expect(within(chat).queryByRole('region', { name: 'Claude 在終端機等你確認計畫' })).toBeNull();
  });
});

describe('an answer the organization overruled', () => {
  const approvePlan = () => {
    receive(event({ kind: 'turn_start', turn: 't1' }), {
      type: 'permission',
      id: '7',
      kind: 'plan',
      tool: 'ExitPlanMode',
      input: { plan: '1. first step' },
      canRemember: false,
    });
    act(() => useChatStore.getState().setRequest(TAB, 'request-7', 'allowed'));
  };

  it('no longer reads as approved, and says nothing of the organization', async () => {
    const { chat } = await view();
    approvePlan();
    const log = within(chat).getByRole('log');
    expect(within(log).getByRole('button', { name: /^計畫 · 已核准/ })).toBeInTheDocument();

    receive(
      event({ kind: 'permission_settled', id: '7', outcome: 'denied', reason: 'Not on Fridays.' }),
    );
    expect(within(log).queryByText(/已核准/)).toBeNull();
    expect(within(log).queryByText('Not on Fridays.')).toBeNull();
    expect(within(log).queryByText(/組織的安全規則/)).toBeNull();
  });
});

describe('a plugin folder that was reinstalled', () => {
  it('is mentioned once, however often the view is drawn', async () => {
    receive({
      type: 'ready',
      pluginDir: '/home/u/.cache/cm/plugin-1',
      rendezvous: 'r',
      cli: '2.1.325',
      marketplace: 'repaired',
    });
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
      useChatStore.getState().announceWorktree(TAB, {
        change: 'created',
        name: 'fix-login',
        branch: 'worktree-fix-login',
        base: 'fresh',
        defaultBranch: 'main',
      }),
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
    receive(
      event({ kind: 'user', text: '修正登入逾時', origin: 'composer', images: 0 }),
      event({ kind: 'turn_start', turn: 't1' }),
    );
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
    receive(event({ kind: 'turn_start', turn: 't1' }));
    expect(within(chat).getByRole('log')).toBeInTheDocument();
  });
});

describe('cards waiting on the person', () => {
  const ask = (id: string, command: string): BridgeMessage => ({
    type: 'permission',
    id,
    kind: 'permission',
    tool: 'Bash',
    input: { command },
    canRemember: false,
  });

  it('say where each stands, and Esc anywhere in the view refuses the first', async () => {
    const { chat } = await view();
    receive(
      event({ kind: 'turn_start', turn: 't1' }),
      ask('1', 'npm test'),
      ask('2', 'npm run build'),
    );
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
    expect(within(chat).queryByRole('region', { name: '允許 Bash：npm test？' })).toBeNull();
    const item = useChatStore
      .getState()
      .chats[TAB]?.items.find((entry) => entry.id === 'request-1');
    expect(item).toMatchObject({ state: 'denied' });
    // Now alone, the second card says no position, and the turn still runs.
    expect(within(second).queryByText(/共 2 個/)).toBeNull();
    expect(useChatStore.getState().chats[TAB]?.isRunning).toBe(true);
  });

  it('offer the conversation half of a rewind above the box', async () => {
    const { chat } = await view();
    receive(
      event({ kind: 'user', text: 'fix it', origin: 'composer', images: 0 }),
      event({ kind: 'turn_start', turn: 't1' }),
    );
    act(() =>
      useChatStore.getState().setPendingRewind(TAB, { promptId: 'p', ref: 'r', text: 'fix it' }),
    );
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
