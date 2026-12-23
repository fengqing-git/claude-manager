// The line under the conversation says that the CLI compacts it, also with no turn under way.
import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatTranscript } from './ChatTranscript';
import { useChatStore } from './chatStore';
import { addItems, patchChat, showChat } from './chatTestKit';

const TAB = 'tab';
const NOW = 1_800_000_000_000;

function Live() {
  const isRunning = useChatStore((state) => state.chats[TAB]?.isRunning === true);
  return (
    <ChatTranscript tabId={TAB} isRunning={isRunning} isAwaiting={false} onShowTerminal={vi.fn()} />
  );
}

beforeEach(() => {
  vi.spyOn(Date, 'now').mockReturnValue(NOW);
  showChat(TAB);
  addItems(TAB, { kind: 'user', id: 'u1', text: 'Fix the login', images: [] });
});

afterEach(() => {
  vi.restoreAllMocks();
  useChatStore.getState().remove(TAB);
});

it('for a /compact, with how long it has taken and none of the last turn’s tokens', async () => {
  const { unmount } = renderWithProviders(<Live />, { route: '/chat', path: '/chat' });
  await screen.findByText('Fix the login');
  expect(screen.queryByText('正在壓縮對話')).not.toBeInTheDocument();
  act(() => patchChat(TAB, { compactingSince: NOW - 12_000, turnTokens: 300 }));
  expect(screen.getByText('正在壓縮對話')).toHaveAttribute('role', 'status');
  expect(screen.getByText('12s · 正在壓縮對話')).toBeVisible();
  act(() => patchChat(TAB, { compactingSince: null }));
  expect(screen.queryByText('正在壓縮對話')).not.toBeInTheDocument();
  unmount();
});

it('during a turn, in place of thinking', async () => {
  const { unmount } = renderWithProviders(<Live />, { route: '/chat', path: '/chat' });
  await screen.findByText('Fix the login');
  act(() => patchChat(TAB, { isRunning: true, turnStartedAt: NOW - 60_000 }));
  expect(screen.getByText('思考中')).toBeInTheDocument();
  act(() => patchChat(TAB, { compactingSince: NOW - 12_000 }));
  expect(screen.queryByText('思考中')).not.toBeInTheDocument();
  expect(screen.getByText('1m 0s · 正在壓縮對話')).toBeVisible();
  unmount();
});
