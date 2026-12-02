import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from './chatStore';
import { patchChat, showChat } from './chatTestKit';
import { closeTerminalMenu } from './terminalMenu';
import { tryDesktop } from './viewer/daemonCommands';

vi.mock('./viewer/daemonCommands', () => ({ tryDesktop: vi.fn() }));

afterEach(() => {
  vi.mocked(tryDesktop).mockReset();
  useChatStore.setState({ chats: {} });
});

describe('closing the menu', () => {
  it('asks the daemon, which presses Esc only for a menu, and reads its refusals', async () => {
    showChat('tab');
    patchChat('tab', { terminalMenu: true });
    vi.mocked(tryDesktop).mockResolvedValueOnce({ key: 'k1' });
    expect(await closeTerminalMenu('tab')).toBe('closed');
    expect(tryDesktop).toHaveBeenCalledWith('tab', 'menu', { kind: 'closeMenu' });
    vi.mocked(tryDesktop).mockResolvedValueOnce({
      error: { code: 'busy', message: 'a card waits', params: { reason: 'inTerminal' } },
    });
    expect(await closeTerminalMenu('tab')).toBe('answerThere');
    vi.mocked(tryDesktop).mockResolvedValueOnce({
      error: { code: 'not_found', message: 'no menu' },
    });
    expect(await closeTerminalMenu('tab')).toBe('gone');
    vi.mocked(tryDesktop).mockResolvedValueOnce({ error: { code: 'internal', message: 'x' } });
    expect(await closeTerminalMenu('tab')).toBe('failed');
  });

  it('asks nothing when no menu holds the terminal', async () => {
    showChat('tab');
    expect(await closeTerminalMenu('tab')).toBe('gone');
    expect(tryDesktop).not.toHaveBeenCalled();
  });
});
