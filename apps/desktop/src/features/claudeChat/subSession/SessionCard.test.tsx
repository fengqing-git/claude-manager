import { fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { RequestCard } from '../PermissionCard';
import { namedIds, ReportRow } from './ReportRow';
import { SessionRecord } from './SessionRecord';
import { askedRequest, skipAsked, startAsked } from './subSessionActions';
import { REPORT_HEAD } from './subSessionModel';
import { keepRecord, useSubSessionStore } from './subSessionStore';

vi.mock('./subSessionActions', async (original) => ({
  ...(await original<typeof import('./subSessionActions')>()),
  askedRequest: vi.fn(() => null),
  startAsked: vi.fn(),
  skipAsked: vi.fn(),
}));

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

const INPUT = {
  title: 'Fix login',
  prompt: 'Fix the token refresh in src/auth.rs.\nThen run the tests.',
  worktree: true,
  folder: null,
  isAsked: false,
};

function item(overrides: Partial<RequestItem> = {}): RequestItem {
  return {
    kind: 'request',
    id: 'request-4',
    request: 'session',
    tool: 'mcp__cm__start_session',
    input: INPUT,
    canRemember: false,
    state: 'pending',
    summary: '',
    suggestions: [],
    ...overrides,
  };
}

let parent = '';

beforeEach(() => {
  parent = useTerminalStore.getState().openTab(1, 'claude', '/Users/me/app', { chat: true });
  vi.mocked(askedRequest).mockReturnValue(null);
  vi.mocked(startAsked).mockClear();
  vi.mocked(skipAsked).mockClear();
});

afterEach(() => {
  useTerminalStore.getState().closeAll();
  useSubSessionStore.setState({ links: {}, titles: {}, records: {} });
});

describe('the start card', () => {
  it('shows what would start, where, and its task, and starts it with the primary keys', async () => {
    const { user } = renderWithProviders(
      <RequestCard tabId={parent} item={item()} position={1} total={1} onLink={vi.fn()} />,
    );
    expect(await screen.findByRole('region', { name: '開始子對話？' })).toBeInTheDocument();
    expect(screen.getByText('Fix login')).toBeInTheDocument();
    expect(screen.getByText('~/app')).toBeInTheDocument();
    expect(screen.getByText('在新的 worktree 中')).toBeInTheDocument();
    expect(screen.getByRole('group', { name: '任務' })).toHaveTextContent('Then run the tests.');
    fireEvent.keyDown(window, { key: 'Enter', metaKey: true, ctrlKey: true });
    expect(startAsked).toHaveBeenCalledWith(parent, 'request-4');
    await user.click(screen.getByRole('button', { name: '略過' }));
    expect(skipAsked).toHaveBeenCalledWith(parent, 'request-4');
  });
});

describe('what a start leaves in the conversation', () => {
  it('names the sub-session and opens it, unfolding the list down to it', async () => {
    const child = useTerminalStore.getState().openTab(1, 'claude', '/Users/me/app', {
      chat: true,
      parent,
      isBackground: true,
    });
    useTerminalStore.getState().setCollapsed(parent, true);
    keepRecord(parent, 'request-4', { child, refusal: null });
    const { user } = renderWithProviders(
      <SessionRecord tabId={parent} item={item({ state: 'allowed' })} />,
    );
    expect(await screen.findByText('Fix login')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '開啟子對話 Fix login' }));
    expect(useTerminalStore.getState().active[1]).toBe(child);
    expect(useTerminalStore.getState().collapsed).toEqual({});
  });

  it('says why one could not start, and that one was skipped', async () => {
    keepRecord(parent, 'request-4', { child: null, refusal: 'folder' });
    const { unmount } = renderWithProviders(
      <SessionRecord tabId={parent} item={item({ state: 'denied' })} />,
    );
    expect(await screen.findByText(/無法開始子對話/)).toHaveTextContent(
      '這個資料夾沒有分享給這個帳號',
    );
    unmount();
    keepRecord(parent, 'request-4', { child: null, refusal: null });
    renderWithProviders(<SessionRecord tabId={parent} item={item({ state: 'denied' })} />);
    expect(await screen.findByText(/已略過子對話/)).toBeInTheDocument();
  });

  it('says when the account was already at the limit the person set', async () => {
    keepRecord(parent, 'request-4', { child: null, refusal: 'busy' });
    renderWithProviders(<SessionRecord tabId={parent} item={item({ state: 'denied' })} />);
    expect(await screen.findByText(/無法開始子對話/)).toHaveTextContent(
      '這個帳號同時進行的任務已達你設定的上限',
    );
  });
});

describe('a report in the parent', () => {
  it('reads as a report, not as the person’s words, with a way to each sub-session', async () => {
    const child = useTerminalStore.getState().openTab(1, 'claude', '/Users/me/app', {
      chat: true,
      parent,
    });
    useTerminalStore.getState().activateTab(1, parent);
    const text = `${REPORT_HEAD}\n\n"Fix login" (id ${child}) finished a turn. Its last reply:\n> Done.`;
    const { user } = renderWithProviders(
      <ReportRow tabId={parent} itemId="user-9" text={text} onLink={vi.fn()} />,
    );
    expect(await screen.findByText('子對話回報')).toBeInTheDocument();
    expect(screen.getByText(/Its last reply/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /開啟/ }));
    expect(useTerminalStore.getState().active[1]).toBe(child);
  });

  it('opens only this conversation’s own sub-sessions, never one a quoted reply names', async () => {
    const store = useTerminalStore.getState();
    const own = store.openTab(1, 'claude', '/Users/me/app', { chat: true, parent });
    const quoted = store.openTab(1, 'claude', '/Users/me/app', { chat: true, parent });
    const elsewhere = store.openTab(1, 'claude', '/Users/me/app', { chat: true });
    const other = store.openTab(2, 'claude', '/Users/me/app', { chat: true });
    const text = [
      REPORT_HEAD,
      `"Fix login" (id ${own}) finished a turn. Its last reply:`,
      `> Also see (id ${quoted}).`,
      `"Docs" (id ${elsewhere}) finished a turn.`,
      `"Keys" (id ${other}) finished a turn.`,
    ].join('\n\n');
    renderWithProviders(<ReportRow tabId={parent} itemId="user-9" text={text} onLink={vi.fn()} />);
    expect(await screen.findByText('子對話回報')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: /開啟/ })).toHaveLength(1);
    expect(namedIds(text.slice(REPORT_HEAD.length))).toEqual([own, elsewhere, other]);
  });
});

describe('where the card says it starts', () => {
  it('is where the conversation works now, as a worktree it moved into', async () => {
    useChatStore.getState().begin(parent);
    useChatStore.getState().receive(parent, {
      type: 'event',
      event: { kind: 'cwd', cwd: '/Users/me/app/.claude/worktrees/fix' },
    });
    renderWithProviders(
      <RequestCard
        tabId={parent}
        item={item({ input: { ...INPUT, worktree: false } })}
        position={1}
        total={1}
        onLink={vi.fn()}
      />,
    );
    expect(await screen.findByText('~/app/.claude/worktrees/fix')).toBeInTheDocument();
    useChatStore.getState().remove(parent);
  });
});
