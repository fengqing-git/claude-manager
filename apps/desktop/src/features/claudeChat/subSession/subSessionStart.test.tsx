// Start on a sub-session's card shows a result only once the background service gave one: the
// card says it is starting, its buttons wait, and then the line it leaves says that it started,
// or why it could not, never first that it started. Played on the stand-in for the daemon, drawn
// as the conversation draws the card and its line.
import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import { LiveRegion } from '@/ui/LiveRegion';
import { escapeChat } from '../chatActions';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { RequestCard } from '../PermissionCard';
import { tabActivityOf } from '../tabActivity';
import { SessionRecord } from './SessionRecord';
import { chat, childOf, pass, startCard } from './subSessionTestParts';
import { playSubSessions } from './subSessionTestPlay';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: (tabId: string) => forgetChat(tabId),
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
  terminalSizeOf: () => null,
}));

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

const play = playSubSessions();
const TASK = { title: 'Fix login', prompt: 'Fix the token refresh.' };
let stops: (() => void)[] = [];

beforeEach(async () => {
  play.setUp();
  play.holdStarts();
  await i18n.changeLanguage('zh-TW');
});
afterEach(async () => {
  for (const stop of stops) stop();
  stops = [];
  await play.tearDown();
});

const isStartCard = (item: ChatItem): item is RequestItem =>
  item.kind === 'request' && item.request === 'session';

/** The start card while it waits, then the line it leaves, as the conversation draws them. */
function StartShown({ tabId }: { tabId: string }) {
  const item = useChatStore((state) => state.chats[tabId]?.items.findLast(isStartCard));
  if (!item) return null;
  return item.state === 'pending' ? (
    <RequestCard tabId={tabId} item={item} position={1} total={1} onLink={() => {}} />
  ) : (
    <SessionRecord tabId={tabId} item={item} />
  );
}

/** How the card reads, each time it changes from now on. */
function follow(tabId: string): string[] {
  const seen: string[] = [];
  const stop = useChatStore.subscribe((state) => {
    const item = state.chats[tabId]?.items.findLast(isStartCard);
    const now = item?.isAnswering ? 'starting' : (item?.state ?? 'none');
    if (seen.at(-1) !== now) seen.push(now);
  });
  stops.push(stop);
  return seen;
}

async function cardFor(): Promise<{ parent: string; card: string }> {
  const parent = await play.openParent();
  const card = await play.askStart(parent, TASK);
  render(
    <>
      <StartShown tabId={parent} />
      <LiveRegion />
    </>,
  );
  return { parent, card };
}

async function pressStart(): Promise<void> {
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: /開始/ }));
    await pass(100);
  });
}

describe('Start on a sub-session’s card', () => {
  it('says it is starting until the daemon says it started', async () => {
    const { parent, card } = await cardFor();
    const seen = follow(parent);
    await pressStart();

    const starting = screen.getByRole('button', { name: '開始中…' });
    expect(starting).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getByRole('button', { name: '略過' })).toBeDisabled();
    expect(screen.queryByText(/已開始子對話/)).toBeNull();
    // Nothing is asked of the person meanwhile: the tab is not amber, and Esc skips nothing.
    expect(tabActivityOf(chat(parent))).not.toBe('waiting');
    expect(escapeChat(parent)).toBe(false);
    // Pressed again, it sends nothing more.
    await act(async () => {
      fireEvent.click(starting);
      fireEvent.keyDown(window, { key: 'Enter', metaKey: true, ctrlKey: true });
      await pass(3000);
    });
    expect(play.answers(parent)).toHaveLength(1);
    expect(screen.getByRole('button', { name: '開始中…' })).toBeInTheDocument();

    await act(() => play.decideStart(card));
    expect(screen.getByText(/已開始子對話/)).toHaveTextContent('Fix login');
    expect(screen.queryByRole('button', { name: '開始中…' })).toBeNull();
    expect(seen).toEqual(['starting', 'allowed']);
    expect(childOf(parent)).toBeDefined();
  });

  it('goes straight from starting to why it could not, never saying it started', async () => {
    const { parent, card } = await cardFor();
    const seen = follow(parent);
    await pressStart();
    expect(screen.getByRole('button', { name: '開始中…' })).toBeInTheDocument();

    await act(() => play.decideStart(card, 'limit'));
    expect(screen.getByText(/無法開始子對話/)).toHaveTextContent('這段對話開著的子對話已達上限');
    expect(screen.queryByText(/已開始子對話/)).toBeNull();
    expect(seen).toEqual(['starting', 'denied']);
    expect(startCard(parent)?.state).toBe('denied');
    expect(childOf(parent)).toBeUndefined();
  });

  it('is told to a screen reader when ⌘↩ starts it from elsewhere', async () => {
    await cardFor();
    const box = document.createElement('textarea');
    document.body.append(box);
    box.focus();
    await act(async () => {
      fireEvent.keyDown(window, { key: 'Enter', metaKey: true, ctrlKey: true });
      await pass(100);
    });
    expect(screen.getByRole('status')).toHaveTextContent('開始中…');
    box.remove();
  });

  it('lets Skip go at once', async () => {
    const { parent } = await cardFor();
    act(() => {
      fireEvent.click(screen.getByRole('button', { name: '略過' }));
    });
    expect(screen.getByText(/已略過子對話/)).toBeInTheDocument();
    await act(() => pass(100));
    expect(play.answers(parent)).toEqual([
      {
        kind: 'answer',
        card: startCard(parent)?.id,
        answer: { kind: 'subSession', isStarted: false },
      },
    ]);
  });
});
