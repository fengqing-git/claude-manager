import { screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { leaveHandover, peekHandover } from './branch/handover';
import { ChatView } from './ChatView';
import { type ChatPhase, INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';

/** What the view asks of the message box, in place of the box itself. */
const box = vi.hoisted(() => ({
  fill: vi.fn(),
  attach: vi.fn(),
  attachFiles: vi.fn(),
  read: vi.fn(() => ({ text: '', images: [], files: [] })),
  focus: vi.fn(),
  sendDraft: vi.fn(async () => {}),
}));

vi.mock('./Composer', async () => {
  const { useImperativeHandle } = await import('react');
  return {
    Composer: ({ ref }: { ref?: React.Ref<typeof box> }) => {
      useImperativeHandle(ref, () => box);
      return <textarea aria-label="訊息" />;
    },
  };
});

const TAB = 'tab';
const image = new Blob(['png'], { type: 'image/png' });
const file = { id: 'f-1', name: 'notes.pdf', file: new Blob(['pdf']) };

async function view(phase: ChatPhase = 'active') {
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase, pane: 'chat' } } });
  const rendered = renderWithProviders(<ChatView tabId={TAB} folder="app" />);
  await screen.findByRole('region', { name: 'Claude 對話' });
  return rendered;
}

beforeEach(() => {
  for (const call of Object.values(box)) call.mockClear();
});
afterEach(() => {
  useChatStore.setState({ chats: {} });
});

describe('what a tab was opened with', () => {
  it('is sent by the message box when it came from a tab that started this one in a worktree', async () => {
    leaveHandover(TAB, {
      text: '修正登入逾時',
      saved: null,
      waiting: [image],
      files: [file],
      send: true,
    });
    await view();
    await waitFor(() => expect(box.sendDraft).toHaveBeenCalledTimes(1));
    expect(box.sendDraft).toHaveBeenCalledWith({
      text: '修正登入逾時',
      images: [image],
      files: [file],
    });
    // The box shows it and sends it itself: nothing is filled in beside that.
    expect(box.fill).not.toHaveBeenCalled();
    expect(box.attach).not.toHaveBeenCalled();
    expect(box.attachFiles).not.toHaveBeenCalled();
    expect(peekHandover(TAB)).toBeNull();
  });

  it('is only put in the box otherwise, for the person to send', async () => {
    leaveHandover(TAB, { text: '再試一次', saved: null, waiting: [image], files: [file] });
    await view();
    await waitFor(() => expect(box.attach).toHaveBeenCalledWith([image]));
    expect(box.attachFiles).toHaveBeenCalledExactlyOnceWith([file]);
    expect(box.fill).toHaveBeenCalledExactlyOnceWith('再試一次');
    expect(box.sendDraft).not.toHaveBeenCalled();
  });

  it('waits for the tab’s chat to be up, and is handed over once', async () => {
    leaveHandover(TAB, { text: '修正登入逾時', saved: null, waiting: [], files: [], send: true });
    const { unmount } = await view('waiting');
    expect(box.sendDraft).not.toHaveBeenCalled();
    expect(peekHandover(TAB)).not.toBeNull();
    unmount();

    await view('active');
    await waitFor(() => expect(box.sendDraft).toHaveBeenCalledTimes(1));
    unmount();
    await view('active');
    expect(box.sendDraft).toHaveBeenCalledTimes(1);
  });
});
