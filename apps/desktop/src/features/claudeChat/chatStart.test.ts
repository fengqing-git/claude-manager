// A tab whose conversation ended, started again: what the daemon kept of it is taken up from the
// host it ran in, which ends after that.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { chatHostOf, holdChatHost, resetChatHosts } from '@/features/terminal/chatHosts';
import { resetHostRecords } from '@/features/terminal/hostRecord';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { DaemonError } from '@/ipc/errors';
import type { ChatHost } from '@/ipc/types';
import { restartTab, startTab } from './chatStart';
import { useChatStore } from './chatStore';
import { forgetChat } from './chatTabs';
import { FakeChatClient, freshHost, settle } from './viewer/daemonTestKit';
import { chatRef, INSTANCE, SESSION } from './viewer/fixtures/daemonLog';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  connectTerminal: vi.fn(),
  reconnectTerminal: vi.fn(),
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
  disposeTerminal: vi.fn(),
}));

const PROGRAM = { kind: 'claude', cwd: '/work' } as const;
const TAKEN_UP = { session: SESSION, isFork: false };

/** Where the tab's conversation ran until the background service restarted. */
const ENDED: ChatHost = {
  ...freshHost('h-old', INSTANCE),
  state: { kind: 'ended', endedBy: 'daemon_restarted' },
  engine: 'daemon',
  chat: chatRef(),
};

let fake: FakeChatClient;
/** Those the background service has. */
let hosts: ChatHost[] = [];
let tabId = '';

const target = () => ({
  client: fake as never,
  instance: INSTANCE,
  appVersion: '0.1.0',
  openLink: vi.fn(),
  copyText: vi.fn(),
  copyFromLinux: vi.fn(),
});

function tab() {
  const opened = useTerminalStore.getState().tabs[tabId];
  if (!opened) throw new Error('no tab');
  return opened;
}

/** The same moments after its `claude` ended: its bridge has yet to. */
const ENDING = {
  ...ENDED,
  state: { kind: 'live' },
  terminal: { state: { kind: 'exited' } },
} as ChatHost;

/** Opens the tab on what ran in `host`. */
function open(options: { resume?: string }, host: ChatHost | null) {
  tabId = useTerminalStore.getState().openTab(7, 'claude', '/work', { chat: true, ...options });
  if (!host) return;
  holdChatHost(tabId, host, fake as never);
  useTerminalStore.getState().updateTab(tabId, { phase: 'exited' });
}

const starts = () => fake.sent('chat.start') as { host: string; resume?: unknown }[];
/** The start and what ended, in the order they were asked for. */
const order = () =>
  fake.calls.flatMap(({ method, params }) => {
    if (method === 'chat.start') return ['start'];
    return method === 'chatHost.end' ? [`end ${(params as { host: string }).host}`] : [];
  });

beforeEach(() => {
  useChatStore.setState({ chats: {}, viewers: {} });
  hosts = [ENDED];
  fake = new FakeChatClient()
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h-1' }))
    .answer('chatHost.list', () => hosts)
    .answer('chatHost.end', () => null)
    .answer('chatHost.update', (params) => {
      const { host, revision } = params as { host: string; revision: number };
      return { ...hosts.find(({ id }) => id === host), revision: revision + 1 };
    })
    .answer('chatHost.create', () => {
      const made = freshHost(`h-${hosts.length}`, INSTANCE);
      hosts.push(made);
      return made;
    })
    .answer('claude.models', () => ({
      instance: INSTANCE,
      engine: 'cli',
      defaultModel: 'claude-opus-6',
      models: [{ id: 'opus', label: 'Opus 6', model: 'claude-opus-6', efforts: ['low', 'high'] }],
    }));
});

afterEach(() => {
  forgetChat(tabId);
  useTerminalStore.getState().closeAll();
  resetHostRecords();
  resetChatHosts();
});

describe('a tab in which nothing was said', () => {
  it('goes on by itself with the conversation the daemon kept, at an effort its model takes', async () => {
    open({}, ENDED);
    await restartTab(tab(), target(), PROGRAM);
    expect(starts()).toEqual([
      expect.objectContaining({ host: 'h-1', folder: '/work', effort: 'high', resume: TAKEN_UP }),
    ]);
    expect(tab().phase).not.toBe('failed');
    await expect.poll(order).toEqual(['start', 'end h-old']);
  });

  it('starts a new one where nothing ran before', async () => {
    open({}, null);
    await startTab(tab(), target(), {});
    expect(starts()).toHaveLength(1);
    expect(starts()[0]).not.toHaveProperty('resume');
  });

  it('starts a new one where the daemon ran none before', async () => {
    const apps: ChatHost = { ...ENDED, engine: 'app', chat: null };
    hosts = [apps];
    open({}, apps);
    await restartTab(tab(), target(), PROGRAM);
    expect(starts()).toHaveLength(1);
    expect(starts()[0]).not.toHaveProperty('resume');
    await expect.poll(order).toEqual(['start', 'end h-old']);
  });
});

describe('a tab in which something was said', () => {
  it('takes its conversation up before the host it ran in ends', async () => {
    open({ resume: SESSION }, ENDED);
    await restartTab(tab(), target(), PROGRAM);
    expect(starts()).toEqual([
      expect.objectContaining({ host: 'h-1', effort: 'xhigh', resume: TAKEN_UP }),
    ]);
    await expect.poll(order).toEqual(['start', 'end h-old']);
  });

  it('does so too while that host still ends', async () => {
    hosts = [ENDING];
    open({ resume: SESSION }, ENDING);
    await restartTab(tab(), target(), PROGRAM);
    expect(starts()).toEqual([expect.objectContaining({ host: 'h-1', resume: TAKEN_UP })]);
    await expect.poll(order).toEqual(['start', 'end h-old']);
  });
});

it('joins its conversation where it runs now, though no host can be made any more', async () => {
  const { terminal } = ENDING;
  const elsewhere = {
    ...ENDING,
    id: 'h-other',
    terminal: { ...terminal, state: { kind: 'running' } },
  };
  hosts = [ENDED, elsewhere as ChatHost];
  fake.answer('chatHost.create', () => {
    throw new DaemonError({ code: 'chat_limit_reached', message: 'full' });
  });
  open({ resume: SESSION }, ENDED);
  await restartTab(tab(), target(), PROGRAM);
  expect(chatHostOf(tabId)?.id).toBe('h-other');
  expect(tab().phase).not.toBe('failed');
  await expect.poll(order).toEqual(['end h-old']);
});

it('keeps the host it ran in for the next try when the start is refused', async () => {
  let isRefused = true;
  fake.answer('chat.start', () => {
    if (isRefused) throw new DaemonError({ code: 'busy', message: 'no' });
    return { chat: chatRef(), host: 'h-1' };
  });
  open({}, ENDED);
  await restartTab(tab(), target(), PROGRAM);
  expect(tab()).toMatchObject({ phase: 'failed', error: { code: 'busy' } });
  await settle();
  expect(order()).toEqual(['start']);
  isRefused = false;
  await restartTab(tab(), target(), PROGRAM);
  expect(starts().map(({ resume }) => resume)).toEqual([TAKEN_UP, TAKEN_UP]);
  await expect.poll(order).toEqual(['start', 'start', 'end h-old']);
});
