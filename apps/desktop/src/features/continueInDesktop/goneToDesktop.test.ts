// Whether a tab says that its conversation went on in Claude Desktop.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { applyChatHostEvent, holdChatHost, resetChatHosts } from '@/features/terminal/chatHosts';
import { liveHost } from '@/features/terminal/heldTestKit';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatHostEndedBy } from '@/ipc/types';
import { hasGoneToDesktop, noteTabWent, saysItWent } from './goneToDesktop';
import { holdingTab, resetMoves } from './moveTestKit';

/** An ended tab, whose host says from now on what ended it. */
function endedTab(endedBy: ChatHostEndedBy) {
  const id = holdingTab();
  useTerminalStore.getState().updateTab(id, { phase: 'exited', exitCode: 0 });
  const host = liveHost({ id }, { state: { kind: 'ended', endedBy } });
  holdChatHost(id, host, { call: vi.fn() } as never);
  const say = (next: ChatHostEndedBy) =>
    applyChatHostEvent({
      event: 'chatHost.changed',
      data: { ...host, revision: 2, state: { kind: 'ended', endedBy: next } },
    });
  const tab = () => useTerminalStore.getState().tabs[id] as TerminalTab;
  return { id, tab, say };
}

afterEach(() => {
  vi.useRealTimers();
  resetMoves();
  resetChatHosts();
});

describe('a conversation that went to Claude Desktop', () => {
  it('is known from the background service, a moment after its session ended', async () => {
    const { id, tab, say } = endedTab('exited');
    expect(hasGoneToDesktop(tab())).toBe(false);
    const said = saysItWent(id);
    say('claude_desktop');
    await expect(said).resolves.toBe(true);
    expect(hasGoneToDesktop(tab())).toBe(true);
    // Known already, nothing is waited for.
    vi.useFakeTimers();
    await expect(saysItWent(id)).resolves.toBe(true);
  });

  it('is not waited for longer than a moment', async () => {
    const { id } = endedTab('exited');
    vi.useFakeTimers();
    const said = saysItWent(id);
    await vi.advanceTimersByTimeAsync(300);
    await expect(said).resolves.toBe(false);
  });

  it.each(['failed', 'exited'] as const)(
    'is known to a tab no host of it says so for (%s)',
    async (phase) => {
      const id = holdingTab();
      const { updateTab } = useTerminalStore.getState();
      const tab = () => useTerminalStore.getState().tabs[id] as TerminalTab;
      updateTab(id, { phase, error: { code: 'busy', message: 'starting' } });
      noteTabWent(id);
      expect(hasGoneToDesktop(tab())).toBe(true);
      expect(tab().error).toBeNull();
      await expect(saysItWent(id)).resolves.toBe(true);
      // One that took it up again meanwhile goes on.
      updateTab(id, { phase: 'connecting', held: undefined });
      noteTabWent(id);
      expect(tab()).toMatchObject({ phase: 'connecting', held: undefined });
    },
  );

  it('is here again once its tab runs', () => {
    const { id, tab } = endedTab('claude_desktop');
    expect(hasGoneToDesktop(tab())).toBe(true);
    useTerminalStore.getState().updateTab(id, { phase: 'connecting' });
    expect(hasGoneToDesktop(tab())).toBe(false);
  });
});
