import { warn } from '@tauri-apps/plugin-log';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { detectHost } from '@/lib/platform';
import { logChatTab } from './sessionLog';

vi.mock('@tauri-apps/plugin-log', () => ({ warn: vi.fn(async () => {}) }));
vi.mock('@/lib/platform', async (original) => ({
  ...(await original<typeof import('@/lib/platform')>()),
  detectHost: vi.fn(() => 'tauri'),
}));

afterEach(() => useTerminalStore.getState().closeAll());

describe('what gui.log hears of a chat tab', () => {
  it('says what happened and whether it was a sub-session holding its own session', async () => {
    const store = useTerminalStore.getState();
    const parent = store.openTab(1, 'claude', '/Users/me/app', { chat: true });
    const child = store.openTab(1, 'claude', '/Users/me/app', { chat: true, parent });
    store.holdSession(child, 'own-session');
    logChatTab(child, "a chat tab's claude ended", { code: 137 });
    await vi.waitFor(() =>
      expect(warn).toHaveBeenCalledWith(
        "a chat tab's claude ended sub_session=true holds_session=true code=137",
      ),
    );
    // Nothing that names the conversation or its folder.
    expect(String(vi.mocked(warn).mock.calls[0]?.[0])).not.toMatch(/own-session|zoe|app/);
  });

  it('writes nothing outside the desktop app', async () => {
    vi.mocked(detectHost).mockReturnValue('browser');
    vi.mocked(warn).mockClear();
    logChatTab('tab-x', 'a chat tab fell back to the terminal', { reason: 'bridge_ended' });
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(warn).not.toHaveBeenCalled();
  });
});
