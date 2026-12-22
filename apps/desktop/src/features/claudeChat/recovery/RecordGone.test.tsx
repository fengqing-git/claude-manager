import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { QueuedMessage } from '@/gen/proto';
import type { Language } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from '../chatStore';
import { createDaemonChat } from '../viewer/daemonState';
import { putDaemonChat } from '../viewer/daemonStore';
import { chatRef } from '../viewer/fixtures/daemonLog';
import { RecordGone } from './RecordGone';
import { startAnew } from './startAnew';

vi.mock('./startAnew', () => ({ startAnew: vi.fn() }));

const queued = (id: string, images: unknown[] = []) =>
  ({ id, key: id, text: id, images, isFailed: false }) as QueuedMessage;

function show(queue: QueuedMessage[] = [], { language = 'zh-TW' as Language, busy = false } = {}) {
  const chat = createDaemonChat(chatRef());
  putDaemonChat('tab-1', { ...chat, viewer: { ...chat.viewer, queue } });
  const [onRetry, onClose] = [vi.fn(), vi.fn()];
  const panel = <RecordGone tabId="tab-1" isRetrying={busy} onRetry={onRetry} onClose={onClose} />;
  return { onRetry, onClose, ...renderWithProviders(panel, { language }) };
}

afterEach(() => {
  vi.mocked(startAnew).mockClear();
  useChatStore.setState({ chats: {}, viewers: {} });
});

describe('a conversation whose record cannot be found', () => {
  it('says so plainly, and does nothing before the person chooses', async () => {
    const { user, onRetry, onClose } = show();
    expect(await screen.findByRole('status')).toHaveTextContent('找不到這段對話的紀錄');
    expect(screen.getByText(/原來的紀錄不會被更動/)).toBeVisible();
    expect(screen.queryByText(/排隊/)).toBeNull();
    expect(startAnew).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '再試一次' }));
    expect(onRetry).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: '開新對話' }));
    expect(startAnew).toHaveBeenCalledExactlyOnceWith('tab-1');
    await user.click(screen.getByRole('button', { name: '關閉' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('takes the keyboard from nothing else, and leads it to its buttons', async () => {
    const { user } = show();
    await screen.findByRole('status');
    await user.tab();
    expect(screen.getByRole('button', { name: '再試一次' })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole('button', { name: '開新對話' })).toHaveFocus();
  });

  it('starts no second one while it is tried again', async () => {
    const { user } = show([], { busy: true });
    await user.click(await screen.findByRole('button', { name: '開新對話' }));
    expect(startAnew).not.toHaveBeenCalled();
  });

  it('says what becomes of the messages that still wait', async () => {
    const { unmount } = show([queued('a'), queued('b')]);
    expect(
      await screen.findByText('排隊的 2 則訊息會放進新對話的輸入框，不會自動送出。'),
    ).toBeVisible();
    unmount();
    show([queued('a', [{ id: 'shot', mediaType: 'image/png' }])]);
    expect(await screen.findByText('還有 1 則訊息在排隊，會留在這個分頁裡。')).toBeVisible();
  });

  it.each([
    ['zh-CN', '找不到这段对话的记录', '再试一次', '开新对话'],
    ['en', 'Can’t find this conversation’s record', 'Try again', 'Start a new conversation'],
    ['ja', 'この会話の記録が見つかりません', 'もう一度試す', '新しい会話を始める'],
  ] as const)('says it in %s', async (language, title, retry, startNew) => {
    show([], { language });
    expect(await screen.findByRole('status')).toHaveTextContent(title);
    expect(screen.getByRole('button', { name: retry })).toBeVisible();
    expect(screen.getByRole('button', { name: startNew })).toBeVisible();
  });
});
