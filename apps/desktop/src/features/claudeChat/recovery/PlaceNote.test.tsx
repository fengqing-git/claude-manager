// A conversation that waits for a place among those its account may run at once: which ones hold
// them, what it says of that, and the way to them.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useHostRecoveries } from '@/features/terminal/hostRecovery';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatRef, ConversationState, Provider } from '@/gen/proto';
import type { DaemonClient } from '@/ipc/client';
import { createMockConnection } from '@/ipc/mock';
import type { ChatListEntry, ChatRunningTasks, Language } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from '../chatStore';
import { createViewer } from '../viewer/chatViewer';
import { placeHolders } from './placeHolders';
import { RecoveryNote } from './RecoveryNote';

const goToChat = vi.hoisted(() => vi.fn());
const revealWhenHeld = vi.hoisted(() => vi.fn());
vi.mock('@/features/terminal/terminalRegistry', () => ({ disposeTerminal: vi.fn() }));
vi.mock('@/features/deskNotices/goToChat', () => ({ goToChat, onGoToChat: () => () => {} }));
vi.mock('@/features/sidebar/pendingTaskReveal', () => ({ revealWhenHeld, revealTask: vi.fn() }));

const SLOT = 2;
const chat = (session: string): ChatRef => ({ instance: ids.personal, session });
const OWN = chat('own');

const entry = (
  session: string,
  state: ConversationState,
  more: Partial<ChatListEntry> = {},
): ChatListEntry => ({
  chat: chat(session),
  provider: 'antigravity',
  title: session,
  project: '/work',
  updatedAt: '2026-12-31T08:00:00Z',
  state,
  isUnseen: false,
  isLinuxOnly: false,
  isHeadless: false,
  ...more,
});
const runs = (session: string, count = 1): ChatRunningTasks => ({
  chat: chat(session),
  tasks: Array.from({ length: count }, (_, at) => ({
    id: `${session}-${at}`,
    kind: 'shell' as const,
    title: 'npm run dev',
    detail: '',
    isBackground: true,
  })),
});

describe('those that hold a place', () => {
  it('are the others with the same agent that are at something, what waits for the person first', () => {
    const live = [
      entry('own', 'idle'),
      entry('replies', 'replying'),
      entry('serves', 'idle'),
      entry('rests', 'idle', { isUnseen: true }),
      entry('asks', 'needsApproval'),
      entry('codex', 'replying', { provider: 'codex' }),
      entry('claude', 'replying', { provider: undefined }),
    ];
    const found = placeHolders(OWN, 'antigravity', live, [runs('serves'), runs('rests', 0)]);
    expect(found.map(({ chat: { session }, activity }) => [session, activity])).toEqual([
      ['asks', 'waiting'],
      ['serves', 'tasks'],
      ['replies', 'working'],
    ]);
  });
});

/** The note in a tab, beside `live` and `running` as the account has them. */
function note(live: ChatListEntry[], running: ChatRunningTasks[] = [], language?: Language) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.agy.play(SLOT, 'apiKey');
  const real = connection.client.call.bind(connection.client);
  const said = { live, running };
  vi.spyOn(connection.client, 'call').mockImplementation(((method, params) => {
    if (method === 'chat.list') return Promise.resolve({ live: said.live, items: [] });
    if (method === 'chat.runningTasks') return Promise.resolve(said.running);
    return real(method, params);
  }) as DaemonClient['call']);
  const provider: Provider = 'antigravity';
  const tab = useTerminalStore.getState().openTab(SLOT, 'claude', '/work', {
    chat: true,
    provider,
  });
  useChatStore.setState({
    viewers: { [tab]: { viewer: createViewer(OWN) } },
  } as never);
  const waits = (isWaiting: boolean) =>
    act(() =>
      useHostRecoveries.setState({
        tabs: isWaiting
          ? {
              [tab]: {
                state: 'waitingForPlace',
                cause: 'unknown',
                attempt: 0,
                at: '2026-12-31T08:00:00Z',
              },
            }
          : {},
      }),
    );
  const onFocusLost = vi.fn();
  waits(true);
  const rendered = renderWithProviders(<RecoveryNote tabId={tab} onFocusLost={onFocusLost} />, {
    connection,
    ...(language ? { language } : {}),
  });
  return { ...rendered, said, waits, onFocusLost };
}

beforeEach(() => {
  goToChat.mockReset();
  revealWhenHeld.mockReset();
});

afterEach(() => {
  act(() => {
    useHostRecoveries.setState({ tabs: {} });
    useChatStore.setState({ chats: {}, viewers: {} });
    useTerminalStore.getState().closeAll();
  });
});

describe('the note of a conversation that waits for a place', () => {
  it('says what it waits for and what makes room, and goes once there is one', async () => {
    const { waits, unmount } = note([entry('own', 'idle')]);
    const words = await screen.findByRole('status');
    await waitFor(() =>
      expect(words).toHaveTextContent(
        '正在等位子，有了就自動送出。 這個帳號同時只能執行 2 段 Antigravity 對話，現在都在忙（協作裡的也算）。想快一點：回答在等你的那段、停掉背景任務，或關掉一段。',
      ),
    );
    // 協作's hold them all: no list has those.
    expect(screen.queryByRole('button')).toBeNull();
    waits(false);
    expect(screen.queryByRole('status')).toBeNull();
    unmount();
  });

  it('leads to those that hold them, and to what one left running', async () => {
    const live = [entry('asks', 'needsApproval', { title: '' }), entry('serves', 'idle')];
    const { user, unmount } = note(live, [runs('serves')]);
    await user.click(await screen.findByRole('button', { name: '看是哪幾段' }));
    const rows = within(await screen.findByRole('menu', { name: '看是哪幾段' }));
    expect(rows.getAllByRole('menuitem').map((row) => row.textContent)).toEqual([
      '新對話等你回答',
      'serves在等背景任務',
    ]);
    await user.click(rows.getByRole('menuitem', { name: /新對話/ }));
    expect(goToChat).toHaveBeenLastCalledWith(chat('asks'));
    expect(revealWhenHeld).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '看是哪幾段' }));
    await user.click(await screen.findByRole('menuitem', { name: /serves/ }));
    expect(goToChat).toHaveBeenLastCalledWith(chat('serves'));
    expect(revealWhenHeld).toHaveBeenCalledWith(SLOT, 'serves', null);
    unmount();
  });

  it('gives the keyboard back to the box when it goes, and only from its button or its menu', async () => {
    const { user, waits, onFocusLost, unmount } = note([entry('asks', 'needsApproval')]);
    const button = await screen.findByRole('button');
    waits(false);
    expect(onFocusLost).not.toHaveBeenCalled();
    waits(true);
    act(() => screen.queryByRole('button')?.focus());
    await waitFor(() => expect(screen.getByRole('button')).not.toBe(button));
    act(() => screen.getByRole('button').focus());
    waits(false);
    expect(onFocusLost).toHaveBeenCalledTimes(1);
    waits(true);
    await user.click(await screen.findByRole('button'));
    await screen.findByRole('menu');
    waits(false);
    expect(onFocusLost).toHaveBeenCalledTimes(2);
    unmount();
  });

  it.each([
    ['zh-CN', '同时只能运行 2 段 Antigravity 对话', '看是哪几段'],
    ['en', 'runs at most 2 Antigravity conversations at once', 'See which ones'],
    ['ja', '同時に動かせる Antigravity の会話は 2 件まで', 'どの会話か見る'],
  ] as const)('says so in %s', async (language, words, button) => {
    const { unmount } = note([entry('asks', 'needsApproval')], [], language);
    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent(words));
    expect(await screen.findByRole('button', { name: button })).toBeVisible();
    unmount();
  });
});
