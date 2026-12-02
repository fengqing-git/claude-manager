import { act, fireEvent, screen } from '@testing-library/react';
import { useState } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatPaneSwitch, PaneSwitch } from './ChatPaneSwitch';
import { showChatPane } from './chatActions';
import { type ChatPane, INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';

vi.mock('./chatRoute', async (original) => ({
  ...(await original<typeof import('./chatRoute')>()),
  send: vi.fn(),
}));
vi.mock('./chatActions', async (original) => ({
  ...(await original<typeof import('./chatActions')>()),
  showChatPane: vi.fn(),
}));
const visibility = vi.hoisted(() => ({ isShown: true }));
vi.mock('./kit/isShown', () => ({ isShown: () => visibility.isShown }));

const TAB = 'tab';

function seed(pane: ChatPane) {
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane } } });
}

/** Ctrl+` as the window hears it; false once a switch took it. */
function flip(): boolean {
  return fireEvent.keyDown(window, { code: 'Backquote', key: '`', ctrlKey: true });
}

function Views({ isInert = false }: { isInert?: boolean }) {
  const [pane, setPane] = useState<ChatPane>('chat');
  return (
    <div inert={isInert}>
      <PaneSwitch value={pane} onChange={setPane} />
    </div>
  );
}

beforeEach(() => {
  visibility.isShown = true;
});

describe('PaneSwitch', () => {
  it('flips the two views by click and by Ctrl+`', async () => {
    const { user } = renderWithProviders(<Views />);
    const chat = await screen.findByRole('radio', { name: '對話' });
    const terminal = screen.getByRole('radio', { name: '終端機' });
    expect(screen.getByRole('radiogroup', { name: '顯示方式' })).toBeVisible();
    expect(chat).toBeChecked();

    await user.click(terminal);
    expect(terminal).toBeChecked();
    expect(flip()).toBe(false);
    expect(chat).toBeChecked();
    expect(flip()).toBe(false);
    expect(terminal).toBeChecked();
  });

  it('leaves the keys alone with other modifiers', async () => {
    renderWithProviders(<Views />);
    const chat = await screen.findByRole('radio', { name: '對話' });
    fireEvent.keyDown(window, { code: 'Backquote', ctrlKey: true, shiftKey: true });
    fireEvent.keyDown(window, { code: 'Backquote', metaKey: true });
    fireEvent.keyDown(window, { code: 'Backquote' });
    expect(chat).toBeChecked();
  });

  it('leaves the keys to the view coming in while it is on its way out', async () => {
    renderWithProviders(<Views isInert />);
    const chat = await screen.findByRole('radio', { name: '對話', hidden: true });
    expect(flip()).toBe(true);
    expect(chat).toBeChecked();
  });

  it('leaves the keys alone while it is out of sight', async () => {
    renderWithProviders(<Views />);
    const chat = await screen.findByRole('radio', { name: '對話' });
    visibility.isShown = false;
    expect(flip()).toBe(true);
    expect(chat).toBeChecked();
  });
});

describe('ChatPaneSwitch', () => {
  it('stays away until the chat is up, then asks the tab for the other view', async () => {
    useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'starting' } } });
    const { user } = renderWithProviders(
      <>
        <h1>分頁</h1>
        <ChatPaneSwitch tabId={TAB} />
      </>,
    );
    await screen.findByRole('heading', { name: '分頁' });
    expect(screen.queryByRole('radiogroup')).toBeNull();

    act(() => seed('chat'));
    await user.click(await screen.findByRole('radio', { name: '終端機' }));
    expect(vi.mocked(showChatPane)).toHaveBeenLastCalledWith(TAB, 'terminal');

    expect(flip()).toBe(false);
    expect(vi.mocked(showChatPane)).toHaveBeenLastCalledWith(TAB, 'terminal');
    act(() => seed('terminal'));
    expect(flip()).toBe(false);
    expect(vi.mocked(showChatPane)).toHaveBeenLastCalledWith(TAB, 'chat');
  });
});
