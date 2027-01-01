import { act, waitFor } from '@testing-library/react';
import { createElement } from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import { type TabPhase, useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { personalConversation } from '@/ipc/mock/conversationIndex';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { type SidebarData, useSidebarData } from './useSidebarData';
import { linuxResumeCommand, type SidebarOpen, useSidebarOpen } from './useSidebarOpen';

const SESSION = '0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f';

describe('linuxResumeCommand', () => {
  it('quotes the folder for the shell', () => {
    expect(linuxResumeCommand({ session: SESSION, projectPath: "/home/claude/it's here" })).toBe(
      `cd '/home/claude/it'\\''s here' && claude --resume ${SESSION}`,
    );
  });

  it('is with the program the conversation belongs to', () => {
    const node = { session: SESSION, projectPath: '/home/claude/app' };
    expect(linuxResumeCommand(node, 'codex')).toBe(
      `cd '/home/claude/app' && codex resume ${SESSION}`,
    );
    expect(linuxResumeCommand(node, 'claude')).toBe(linuxResumeCommand(node));
  });

  it('gives nothing for an id that is not a session, or a folder with a line break', () => {
    expect(linuxResumeCommand({ session: '$(reboot)', projectPath: '/home/x' })).toBeNull();
    expect(linuxResumeCommand({ session: null, projectPath: '/home/x' })).toBeNull();
    expect(linuxResumeCommand({ session: SESSION, projectPath: '/home/x\nreboot' })).toBeNull();
  });
});

describe('the row of a conversation that goes on in a terminal', () => {
  const APP = '/Users/me/Developer/app';
  /** With Codex, in Personal's list. */
  const CODEXS = personalConversation(10);
  const view = sampleInstance('personal');
  const { slot } = view.instance;
  let list: { data: SidebarData; opener: SidebarOpen } | null = null;

  const store = () => useTerminalStore.getState();
  const shown = () => store().active[slot] ?? '';
  const row = () => list?.data.tree.byKey.get(CODEXS);
  const look = (id: string) => act(() => store().activateTab(slot, id));
  const press = () =>
    act(async () => {
      const node = row();
      if (node) await list?.opener.open(node);
    });

  function List() {
    list = { data: useSidebarData(view), opener: useSidebarOpen(view) };
    return null;
  }

  async function show() {
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    connection.scenarios.codex.play(slot, 'signedIn');
    const page = renderWithProviders(createElement(List), { connection });
    await waitFor(() => expect(row()).toMatchObject({ indexed: { session: CODEXS } }));
    return page;
  }

  function openChat(): string {
    const options = { chat: true, provider: 'codex', resume: CODEXS } as const;
    const id = store().openTab(slot, 'claude', APP, options);
    store().updateTab(id, { phase: 'ready' });
    return id;
  }

  function openTerminal(phase: TabPhase = 'ready'): string {
    const continues = { provider: 'codex', session: CODEXS, folder: APP } as const;
    const id = store().openTab(slot, 'shell', APP, { continues });
    store().updateTab(id, { phase });
    return id;
  }

  const openShell = () => store().openTab(slot, 'shell', APP);

  afterEach(() => {
    list = null;
    store().closeAll();
  });

  it('goes back to the side the person left', async () => {
    const [chat, terminal, shell] = [openChat(), openTerminal(), openShell()];
    const { unmount } = await show();
    for (const side of [terminal, chat, terminal]) {
      look(side);
      look(shell);
      await press();
      expect(shown()).toBe(side);
    }
    unmount();
  });

  it.each([
    ['its chat once the terminal ended', 'exited', 'chat'],
    ['a terminal that could not start, which says why', 'failed', 'terminal'],
  ] as const)('goes to %s', async (_, phase, side) => {
    const tabs = { chat: openChat(), terminal: openTerminal(phase) };
    openShell();
    const { unmount } = await show();
    await press();
    expect(shown()).toBe(tabs[side]);
    unmount();
  });

  it('goes to the terminal that is all that is left, and opens nothing', async () => {
    const [terminal, shell] = [openTerminal(), openShell()];
    const { unmount } = await show();
    await press();
    expect(shown()).toBe(terminal);
    expect(new Set(store().order[slot])).toEqual(new Set([terminal, shell]));
    unmount();
  });

  it('takes the conversation up in a chat again when the terminal left of it ended', async () => {
    const terminal = openTerminal('exited');
    openShell();
    const { unmount } = await show();
    await press();
    expect(shown()).not.toBe(terminal);
    expect(store().tabs[shown()]).toMatchObject({ chat: true, provider: 'codex', resume: CODEXS });
    unmount();
  });
});
