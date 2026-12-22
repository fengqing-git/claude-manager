import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { duplicateConversation } from '@/features/terminal/conversationActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatControls } from '@/gen/proto';
import type { ChatMode } from './chatModel';
import { useChatStore } from './chatStore';
import { forgetChat } from './chatTabs';
import { forgetFolderPrefs, rememberFolderPrefs } from './prefs/folderPrefs';
import { followTabModes } from './tabMode';
import { startDaemonTab } from './viewer/daemonStart';
import { FakeChatClient, freshHost } from './viewer/daemonTestKit';
import { CONTROLS, chatRef, DaemonLog, INSTANCE, SESSION } from './viewer/fixtures/daemonLog';
import { userBody } from './viewer/fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
  disposeTerminal: vi.fn(),
}));

let fake: FakeChatClient;
let log: DaemonLog;

const terminal = () => useTerminalStore.getState();
const modeOf = (tabId: string) => terminal().tabs[tabId]?.mode;

function show(controls: Partial<ChatControls>): void {
  log.setControls(controls);
  fake.watch.push('events', log.batch());
}
/** The conversation is in `mode`, with no switch on its way. */
const settleIn = (mode: ChatMode) => show({ mode, switching: undefined });

function say(): void {
  log.add('user-1', userBody('go on'));
  fake.watch.push('events', log.batch());
}

/** A tab whose conversation the daemon started in `launched`, and whose `claude` runs. */
async function openTab(launched: ChatMode, mode?: ChatMode): Promise<string> {
  const tabId = terminal().openTab(4, 'claude', '/work', { chat: true, ...(mode ? { mode } : {}) });
  await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
  log = new DaemonLog();
  log.controls = { ...CONTROLS, mode: launched };
  terminal().updateTab(tabId, { phase: 'ready' });
  fake.watch.watching('main:tab').push('opened', log.opened());
  return tabId;
}

beforeEach(() => {
  followTabModes();
  useChatStore.setState({ chats: {}, viewers: {} });
  fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }));
});

afterEach(() => {
  forgetFolderPrefs();
  for (const tabId of Object.keys(terminal().tabs)) {
    forgetChat(tabId);
    releaseChatHost(tabId);
    terminal().closeTab(tabId);
  }
});

describe('the mode a tab starts again in', () => {
  it('is the one its conversation is in, however it came there', async () => {
    const tabId = await openTab('acceptEdits', 'acceptEdits');
    settleIn('plan');
    expect(modeOf(tabId)).toBe('plan');
    settleIn('default');
    expect(modeOf(tabId)).toBe('default');
  });

  it('is the one it started in once something was said, whatever its folder keeps', async () => {
    const tabId = await openTab('default');
    expect(modeOf(tabId)).toBeUndefined();
    say();
    expect(modeOf(tabId)).toBe('default');
  });

  it('is never full access: its folder’s instead, or manual approval', async () => {
    const tabId = await openTab('bypass', 'bypass');
    expect(modeOf(tabId)).toBe('default');
    const copy = duplicateConversation(tabId, SESSION) ?? '';
    expect(terminal().tabs[copy]).toMatchObject({ resume: SESSION, fork: true, mode: 'default' });
    rememberFolderPrefs(INSTANCE, '/work', { mode: 'acceptEdits' });
    // One a phone started, with nothing said in it yet.
    expect(modeOf(await openTab('bypass'))).toBe('acceptEdits');
  });

  it('is said to the daemon, which would go back to the full access it started in', async () => {
    const tabId = await openTab('bypass', 'bypass');
    await startDaemonTab(tabId, fake as never, freshHost('h2', INSTANCE), { resume: SESSION });
    const again = fake.sent('chat.start').at(-1);
    expect(again).toMatchObject({ mode: 'default', resume: { session: SESSION } });
    expect(again).not.toHaveProperty('confirmDangerous');
  });

  it('is the one full access was left for', async () => {
    const tabId = await openTab('bypass', 'bypass');
    show({ switching: { mode: 'plan' } });
    expect(modeOf(tabId)).toBe('default');
    settleIn('plan');
    expect(modeOf(tabId)).toBe('plan');
    expect(modeOf(duplicateConversation(tabId, SESSION) ?? '')).toBe('plan');
  });

  it('waits for a switch to be over, and for the terminal and `claude` to be there', async () => {
    const tabId = await openTab('default', 'bypass');
    // As before its `claude` said hello: only what the daemon starts from.
    terminal().updateTab(tabId, { phase: 'connecting', mode: 'bypass' });
    show({ mode: 'default', model: undefined });
    terminal().updateTab(tabId, { phase: 'ready' });
    expect(modeOf(tabId)).toBe('bypass');
    terminal().updateTab(tabId, { phase: 'connecting' });
    show({ mode: 'acceptEdits', model: 'claude-opus-5-5' });
    expect(modeOf(tabId)).toBe('bypass');
    show({ mode: 'acceptEdits', switching: { mode: 'plan' } });
    terminal().updateTab(tabId, { phase: 'ready' });
    expect(modeOf(tabId)).toBe('bypass');
    settleIn('plan');
    expect(modeOf(tabId)).toBe('plan');
  });

  it('is written only when it changed', async () => {
    const tabId = await openTab('plan', 'plan');
    say();
    const { tabs } = terminal();
    settleIn('plan');
    expect(terminal().tabs).toBe(tabs);
    expect(modeOf(tabId)).toBe('plan');
  });
});
