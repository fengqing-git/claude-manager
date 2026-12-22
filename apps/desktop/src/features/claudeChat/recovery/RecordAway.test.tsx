import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { QueuedMessage } from '@/gen/proto';
import type { Language } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from '../chatStore';
import { createDaemonChat } from '../viewer/daemonState';
import { putDaemonChat } from '../viewer/daemonStore';
import { chatRef } from '../viewer/fixtures/daemonLog';
import { RecordAway } from './RecordAway';

const queued = (id: string): QueuedMessage => ({
  id,
  key: id,
  text: id,
  images: [],
  isFailed: false,
});

function show(queue: QueuedMessage[] = [], { language = 'zh-TW' as Language, busy = false } = {}) {
  const chat = createDaemonChat(chatRef());
  putDaemonChat('tab-1', { ...chat, viewer: { ...chat.viewer, queue } });
  const [onRetry, onClose] = [vi.fn(), vi.fn()];
  const panel = <RecordAway tabId="tab-1" isRetrying={busy} onRetry={onRetry} onClose={onClose} />;
  return { onRetry, onClose, ...renderWithProviders(panel, { language }) };
}

afterEach(() => {
  useChatStore.setState({ chats: {}, viewers: {} });
});

describe('a conversation whose folder is not connected yet', () => {
  it('says why it was not started, and offers to try again but no new one', async () => {
    const { user, onRetry, onClose } = show();
    expect(await screen.findByRole('status')).toHaveTextContent('對話資料夾還沒接上');
    expect(screen.getByText(/可能接到舊的一份，所以先不啟動。/)).toBeVisible();
    expect(screen.getByText(/一直這樣，就重新啟動這個帳號。/)).toBeVisible();
    expect(screen.queryByText(/排隊/)).toBeNull();
    expect(screen.queryByRole('button', { name: '開新對話' })).toBeNull();
    await user.click(screen.getByRole('button', { name: '再試一次' }));
    expect(onRetry).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: '關閉' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('leads the keyboard to its buttons', async () => {
    const { user } = show();
    await screen.findByRole('status');
    await user.tab();
    expect(screen.getByRole('button', { name: '再試一次' })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole('button', { name: '關閉' })).toHaveFocus();
  });

  it('tries no second time while it is tried again', async () => {
    const { user, onRetry } = show([], { busy: true });
    await user.click(await screen.findByRole('button', { name: '再試一次' }));
    expect(onRetry).not.toHaveBeenCalled();
  });

  it('says that the messages that still wait stay in the tab', async () => {
    show([queued('a'), queued('b')]);
    expect(await screen.findByText('還有 2 則訊息在排隊，會留在這個分頁裡。')).toBeVisible();
  });

  it.each([
    ['zh-CN', '对话文件夹还没连上', '再试一次'],
    ['en', 'The conversations folder isn’t connected yet', 'Try again'],
    ['ja', '会話フォルダがまだつながっていません', 'もう一度試す'],
  ] as const)('says it in %s', async (language, title, retry) => {
    show([], { language });
    expect(await screen.findByRole('status')).toHaveTextContent(title);
    expect(screen.getByRole('button', { name: retry })).toBeVisible();
  });
});
