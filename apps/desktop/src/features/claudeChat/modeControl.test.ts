import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatMode } from './chatModel';
import { useChatStore } from './chatStore';
import { forgetChat } from './chatTabs';
import { cycleMode } from './ModePicker';
import { pickMode } from './modeControl';
import { forgetFolderPrefs, readFolderPrefs, rememberFolderPrefs } from './prefs/folderPrefs';
import { startDaemonTab } from './viewer/daemonStart';
import { FakeChatClient, freshHost, settle } from './viewer/daemonTestKit';
import { chatRef, DaemonLog, INSTANCE, iso, START_MS } from './viewer/fixtures/daemonLog';
import { userBody } from './viewer/fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const FOLDER = '/work';

let tabId = '';
let fake: FakeChatClient;
let log: DaemonLog;
/** What the next `chat.command` is refused with. */
let refusal: unknown = null;

const kept = () => readFolderPrefs(INSTANCE, FOLDER).mode;
const push = () => fake.watch.push('events', log.batch());

/** The CLI's footer shows `mode`, and no switch is on its way any more. */
function reach(mode: ChatMode): void {
  log.setControls({ mode, switching: undefined });
  push();
}

/** One press of Shift+Tab, which the CLI answers by going to `mode`. */
async function press(mode: ChatMode): Promise<void> {
  const pressed = cycleMode(tabId);
  await settle();
  reach(mode);
  await pressed;
}

/** The person's message goes in, and its turn runs. */
function say(id: string): void {
  log.add(id, userBody('go on'));
  log.setStatus({ state: 'replying', turnStartedAt: iso(START_MS) });
  push();
}

beforeEach(async () => {
  useChatStore.setState({ chats: {}, viewers: {} });
  refusal = null;
  fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.command', () => {
      if (refusal) throw refusal;
      return { outcome: 'done' };
    });
  tabId = useTerminalStore.getState().openTab(4, 'claude', FOLDER, { chat: true });
  await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
  log = new DaemonLog();
  fake.watch.watching('main:tab').push('opened', log.opened());
});

afterEach(() => {
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
  forgetFolderPrefs();
});

describe('the mode a folder keeps after Shift+Tab', () => {
  it('stays as it was when the keys only passed through a mode to plan mode', async () => {
    rememberFolderPrefs(INSTANCE, FOLDER, { mode: 'default' });
    await press('acceptEdits');
    await press('plan');
    say('user-1');
    expect(kept()).toBe('default');
  });

  it('is the one a message went out in, from that message on', async () => {
    rememberFolderPrefs(INSTANCE, FOLDER, { mode: 'default' });
    await press('acceptEdits');
    expect(kept()).toBe('default');
    say('user-1');
    expect(kept()).toBe('acceptEdits');
  });

  it('waits for a new message: one sent before the keys were pressed does not count', async () => {
    say('user-1');
    await press('acceptEdits');
    log.setStatus({ state: 'idle' }, ['turnStartedAt']);
    push();
    // Claude goes on by itself, as when a background task ended.
    log.setStatus({ state: 'replying', turnStartedAt: iso(START_MS + 1000) });
    push();
    expect(kept()).toBeNull();
    say('user-2');
    expect(kept()).toBe('acceptEdits');
  });

  it('is not one left again in the terminal before anything was sent', async () => {
    await press('acceptEdits');
    reach('default');
    reach('acceptEdits');
    say('user-1');
    expect(kept()).toBeNull();
  });
});

describe('the mode a folder keeps after a pick from the menu', () => {
  it('is the picked one once the tab is in it, with nothing sent yet', async () => {
    const picked = pickMode(tabId, 'acceptEdits');
    await settle();
    expect(kept()).toBeNull();
    reach('acceptEdits');
    expect(await picked).toBe('done');
    expect(kept()).toBe('acceptEdits');
  });

  it('is not one the CLI would not go to, or one refused at once', async () => {
    const picked = pickMode(tabId, 'auto');
    await settle();
    log.setControls({ switching: { mode: 'auto' } });
    push();
    await settle();
    reach('default');
    expect(await picked).toBe('failed');
    expect(kept()).toBeNull();
    refusal = { code: 'busy', message: 'asking', params: { reason: 'inTerminal' } };
    expect(await pickMode(tabId, 'acceptEdits')).toBe('asking');
    expect(kept()).toBeNull();
  });

  it('is not one that Shift+Tab went on from before the tab was in it', async () => {
    const picked = pickMode(tabId, 'acceptEdits');
    const pressed = cycleMode(tabId);
    await settle();
    reach('plan');
    expect(await picked).toBe('done');
    await pressed;
    expect(kept()).toBeNull();
  });
});
