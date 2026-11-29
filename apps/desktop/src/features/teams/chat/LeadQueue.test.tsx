import { act, screen, waitFor, within } from '@testing-library/react';
import { useRef } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { createDaemonChat } from '@/features/claudeChat/viewer/daemonState';
import { feedViewer, putDaemonChat } from '@/features/claudeChat/viewer/daemonStore';
import { chatRef, DaemonLog, iso, START_MS } from '@/features/claudeChat/viewer/fixtures/daemonLog';
import { DESKTOP } from '@/features/claudeChat/viewer/fixtures/parity';
import { activateView, INITIAL_VIEW } from '@/features/claudeChat/viewer/viewState';
import type { QueuedMessage } from '@/gen/proto';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useLeadFocusTarget } from './focusLead';
import { LeadQueue } from './LeadQueue';

const waitingQueue = vi.hoisted(() => ({ takeBack: vi.fn(() => true), discard: vi.fn() }));
vi.mock('@/features/claudeChat/queue/waitingQueue', async (original) => ({
  ...(await original<object>()),
  takeBack: waitingQueue.takeBack,
  discard: waitingQueue.discard,
}));
vi.mock('@/ui/LiveRegion', () => ({ announce: vi.fn() }));

const KEY = 'team-goal-o9test';

const queued = (id: string, key: string, text: string): QueuedMessage => ({
  id,
  key,
  text,
  images: [],
  isFailed: false,
});

/** 監工's box for the goal, as the conversation draws it under the queue. */
function Box() {
  const field = useRef<HTMLTextAreaElement>(null);
  useLeadFocusTarget(field, 'o9test');
  return <textarea ref={field} aria-label="跟監工說話" />;
}

const lastEntry = (region: HTMLElement) =>
  within(region).getAllByRole('listitem').at(-1) as HTMLElement;

function open(log: DaemonLog) {
  putDaemonChat(KEY, createDaemonChat(chatRef(), activateView(INITIAL_VIEW)));
  act(() => {
    feedViewer(KEY, { kind: 'opened', opened: log.opened() });
  });
}

beforeEach(() => {
  useChatStore.setState({ chats: {}, viewers: {} });
  waitingQueue.takeBack.mockClear();
  waitingQueue.discard.mockClear();
});

describe('what waits to go to 監工', () => {
  it('shows the goal’s first message and the person’s, saying they go once Claude Code is ready', async () => {
    const log = new DaemonLog();
    log.queue = [
      queued('q1', 'lead-1', '把設定頁改成兩欄'),
      queued('q2', 'news-1', '協作更新'),
      queued('q3', 'send-3', '順便看一下 Windows'),
    ];
    open(log);
    const { user } = renderWithProviders(<LeadQueue chatKey={KEY} />);
    const region = await screen.findByRole('region', { name: '等著送給監工的訊息' });
    expect(within(region).getByText('把設定頁改成兩欄')).toBeVisible();
    expect(within(region).getByText('順便看一下 Windows')).toBeVisible();
    // The daemon's team news is no message of the person's.
    expect(within(region).queryByText('協作更新')).toBeNull();
    // When they go is said once, under the last of them.
    expect(within(region).getByText('等 Claude Code 準備好就送出')).toBeVisible();
    expect(within(lastEntry(region)).getByText('等 Claude Code 準備好就送出')).toBeVisible();
    // Only the person's own send can be withdrawn, into the box; the goal's own words stay.
    const [first, mine] = within(region).getAllByRole('listitem');
    expect(within(first as HTMLElement).queryByRole('button')).toBeNull();
    expect(within(mine as HTMLElement).getAllByRole('button')).toHaveLength(1);
    await user.click(within(mine as HTMLElement).getByRole('button', { name: '撤回' }));
    expect(waitingQueue.takeBack).toHaveBeenCalledWith(KEY, 'q3');
    // Withdrawing keeps the words: nothing is thrown away from here.
    expect(waitingQueue.discard).not.toHaveBeenCalled();
  });

  it('says a message waits for the turn while one runs, and nothing once it is simply ready', async () => {
    const log = new DaemonLog();
    log.queue = [queued('q1', 'send-1', '再加一件事')];
    log.status = {
      state: 'replying',
      isLive: true,
      turnStartedAt: iso(START_MS),
      turnTokens: 0,
    };
    open(log);
    renderWithProviders(<LeadQueue chatKey={KEY} />);
    expect(await screen.findByText('排在這一輪之後送出')).toBeVisible();
    act(() => {
      useChatStore.getState().changeViewer(KEY, (state) => ({
        ...state,
        viewer: { ...state.viewer, status: { state: 'idle', isLive: true, turnTokens: 0 } },
      }));
      feedViewer(KEY, { kind: 'desktop', desktop: DESKTOP });
    });
    expect(screen.getByText('再加一件事')).toBeVisible();
    expect(screen.queryByText('排在這一輪之後送出')).toBeNull();
    expect(screen.queryByText('等 Claude Code 準備好就送出')).toBeNull();
  });

  it('moves the keyboard to the next one taken back, and to the box after the last', async () => {
    const log = new DaemonLog();
    log.queue = [
      queued('q1', 'lead-1', '把設定頁改成兩欄'),
      queued('q2', 'send-2', '先看 Windows'),
      queued('q3', 'send-3', '再看 Mac'),
    ];
    open(log);
    const { user } = renderWithProviders(
      <>
        <LeadQueue chatKey={KEY} goal="o9test" />
        <Box />
      </>,
    );
    const region = await screen.findByRole('region', { name: '等著送給監工的訊息' });
    const [first, second] = within(region).getAllByRole('button', { name: '撤回' });
    (first as HTMLElement).focus();
    await user.keyboard('{Enter}');
    expect(waitingQueue.takeBack).toHaveBeenCalledWith(KEY, 'q2');
    await waitFor(() => expect(second).toHaveFocus());
    // The last one taken back: the words are in the box, and so is the keyboard.
    act(() => {
      log.setQueue([log.queue[0], log.queue[2]] as QueuedMessage[]);
      feedViewer(KEY, { kind: 'events', batch: log.batch() });
    });
    const [only] = within(region).getAllByRole('button', { name: '撤回' });
    (only as HTMLElement).focus();
    await user.keyboard('{Enter}');
    await waitFor(() => expect(screen.getByRole('textbox', { name: '跟監工說話' })).toHaveFocus());
  });

  it('takes nothing back when only watched', async () => {
    const log = new DaemonLog();
    log.queue = [
      queued('q1', 'lead-1', '把設定頁改成兩欄'),
      queued('q3', 'send-3', '順便看一下 Windows'),
    ];
    open(log);
    renderWithProviders(<LeadQueue chatKey={KEY} isReadOnly />);
    const region = await screen.findByRole('region', { name: '等著送給監工的訊息' });
    expect(within(region).getByText('順便看一下 Windows')).toBeVisible();
    expect(within(region).queryByRole('button')).toBeNull();
  });

  it('draws nothing when nothing waits', () => {
    open(new DaemonLog());
    const { container } = renderWithProviders(<LeadQueue chatKey={KEY} />);
    expect(container.querySelector('section')).toBeNull();
  });
});
