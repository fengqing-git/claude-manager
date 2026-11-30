import { act, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { type ChatItem, INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { NoticeRow } from './SystemRows';

const closeTerminalMenu = vi.hoisted(() => vi.fn(async () => 'closed' as const));
vi.mock('../terminalMenu', async (original) => ({
  ...(await original<typeof import('../terminalMenu')>()),
  closeTerminalMenu,
}));

type Notice = Extract<ChatItem, { kind: 'notice' }>;

const blocked = (id: string): Notice => ({
  kind: 'notice',
  id,
  code: 'submit_blocked',
  detail: 'dialog',
});

function chat(items: readonly ChatItem[], terminalMenu: boolean) {
  act(() =>
    useChatStore.setState({
      chats: { tab: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', items, terminalMenu } },
    }),
  );
}

afterEach(() => {
  closeTerminalMenu.mockClear();
  act(() => useChatStore.setState({ chats: {} }));
});

describe('a message a menu in the terminal turned away', () => {
  it('offers to close the menu, on the latest such row only', async () => {
    const [older, latest] = [blocked('n1'), blocked('n2')];
    chat([older, latest], true);
    renderWithProviders(
      <>
        <NoticeRow tabId="tab" item={older} onShowTerminal={() => {}} />
        <NoticeRow tabId="tab" item={latest} onShowTerminal={() => {}} />
      </>,
    );
    const closes = await screen.findAllByRole('button', { name: '關閉終端機裡的選單' });
    expect(closes).toHaveLength(1);
    const [first, second] = screen.getAllByRole('alert');
    expect(second).toHaveTextContent('終端機裡開著一個 Claude Code 選單');
    expect(first).toHaveTextContent('終端機正在等你回答');
    await userEvent.click(closes[0] as HTMLElement);
    expect(closeTerminalMenu).toHaveBeenCalledWith('tab');
  });

  it('only says to answer in the terminal when nothing says a menu holds it', async () => {
    const notice = blocked('n1');
    chat([notice], false);
    const onShowTerminal = vi.fn();
    renderWithProviders(<NoticeRow tabId="tab" item={notice} onShowTerminal={onShowTerminal} />);
    expect(await screen.findByRole('alert')).toHaveTextContent('終端機正在等你回答');
    expect(screen.queryByRole('button', { name: '關閉終端機裡的選單' })).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: '到終端機看' }));
    expect(onShowTerminal).toHaveBeenCalledTimes(1);
  });
});
