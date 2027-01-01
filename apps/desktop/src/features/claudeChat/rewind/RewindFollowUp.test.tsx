import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { type ChatState, INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { actAsViewer } from '../chatTestKit';
import type { BackgroundTask } from '../tasks/taskModel';
import { RewindFollowUp } from './RewindFollowUp';
import { cancelRewind, finishRewind, type RewindPoint } from './rewindActions';

vi.mock('./rewindActions', async (original) => ({
  ...(await original<typeof import('./rewindActions')>()),
  finishRewind: vi.fn(async () => 'done'),
  cancelRewind: vi.fn(),
}));

const TAB = 'tab';
const POINT: RewindPoint = { promptId: 'p1', ref: 'r1', text: 'fix the login timeout' };
const DRAFT = { text: 'draft', images: [], files: [] };
const readDraft = () => DRAFT;

function seed(over: Partial<ChatState> = {}) {
  useChatStore.setState({
    chats: {
      [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', pendingRewind: POINT, ...over },
    },
  });
}

function card() {
  const onClosed = vi.fn();
  const rendered = renderWithProviders(
    <RewindFollowUp tabId={TAB} readDraft={readDraft} onClosed={onClosed} />,
  );
  return { ...rendered, onClosed };
}

const NAME = '檔案還原好了嗎？接著把對話倒回到「fix the login timeout」之前。';
const region = () => screen.queryByRole('region', { name: NAME });

beforeEach(() => {
  actAsViewer();
  vi.mocked(finishRewind).mockClear();
  vi.mocked(cancelRewind).mockClear();
});
afterEach(() => toastQueue.clear());

describe('the card after files were handed over', () => {
  it('shows only while a rewind waits for its conversation half', async () => {
    seed();
    card();
    expect(await screen.findByRole('region', { name: NAME })).toBeInTheDocument();
    act(() => useChatStore.getState().setPendingRewind(TAB, null));
    expect(region()).toBeNull();
    act(() => useChatStore.getState().setPendingRewind(TAB, POINT));
    expect(region()).toBeInTheDocument();
  });

  it('rewinds the conversation with what is in the box', async () => {
    seed();
    const { user } = card();
    await user.click(await screen.findByRole('button', { name: '倒回對話' }));
    expect(finishRewind).toHaveBeenCalledExactlyOnceWith(TAB, readDraft);
  });

  it('can be put away, and gives the keyboard back', async () => {
    seed();
    const { user, onClosed } = card();
    await user.click(await screen.findByRole('button', { name: '先不要' }));
    expect(cancelRewind).toHaveBeenCalledExactlyOnceWith(TAB);
    expect(onClosed).toHaveBeenCalledTimes(1);
    expect(finishRewind).not.toHaveBeenCalled();
  });

  it('asks first when background tasks would stop', async () => {
    seed({ tasks: [{ id: 't', state: 'running' } as BackgroundTask] });
    const { user } = card();
    await user.click(await screen.findByRole('button', { name: '倒回對話' }));
    expect(
      await screen.findByRole('alertdialog', { name: '倒回到這則訊息？' }),
    ).toBeInTheDocument();
    expect(finishRewind).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '倒回' }));
    expect(finishRewind).toHaveBeenCalledWith(TAB, readDraft);
  });

  it('says so when the conversation could not be copied', async () => {
    vi.mocked(finishRewind).mockResolvedValueOnce('failed');
    seed();
    const { user } = card();
    await user.click(await screen.findByRole('button', { name: '倒回對話' }));
    expect(await screen.findByText('沒辦法從這則訊息分出對話')).toBeInTheDocument();
  });
});
