import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { QueuedMessage } from '@/gen/proto';
import { peekHandover, takeHandover } from '../branch/handover';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { MAX_PROMPT_CHARS } from '../composerFiles';
import { addDraftFiles, addDraftImages, readDraft, setDraftText } from '../draft/draftStore';
import { startDaemonTab } from '../viewer/daemonStart';
import { FakeChatClient, freshHost } from '../viewer/daemonTestKit';
import { chatRef, DaemonLog, INSTANCE } from '../viewer/fixtures/daemonLog';
import { startFresh } from './freshStart';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

let tabId = '';

const waits = (id: string, text: string): QueuedMessage => ({
  id,
  key: id,
  text,
  images: [],
  isFailed: false,
});

beforeEach(async () => {
  useChatStore.setState({ chats: {}, viewers: {} });
  const back = ['then the tests', 'and the docs'];
  const fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.command', () => ({ outcome: 'withdrawn', text: back.shift(), images: [] }));
  tabId = useTerminalStore.getState().openTab(4, 'claude', '/work', { chat: true });
  await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
  const log = new DaemonLog();
  log.setQueue([waits('q1', 'then the tests'), waits('q2', 'and the docs')]);
  fake.watch.watching('main:tab').push('opened', log.opened());
});

afterEach(() => {
  const terminal = useTerminalStore.getState();
  for (const id of Object.keys(terminal.tabs)) {
    takeHandover(id);
    forgetChat(id);
    releaseChatHost(id);
    terminal.closeTab(id);
  }
});

it('takes what waited and what is in the box along, after the summary', async () => {
  setDraftText(tabId, 'and push it');
  addDraftFiles(tabId, [{ id: 'f1', name: 'notes.txt', file: new Blob(['x']) }]);
  addDraftImages(tabId, [{ id: 'p1', ext: 'png', preview: '', file: new Blob(['x']) }]);
  const opened = startFresh(tabId, 'What we did so far') ?? '';
  expect(peekHandover(opened)?.text).toBe('What we did so far');
  await vi.waitFor(() =>
    expect(readDraft(opened)).toMatchObject({
      text: 'then the tests\nand the docs\nand push it',
      images: [{ id: 'p1' }],
      files: [{ id: 'f1' }],
    }),
  );
  expect(readDraft(tabId).text).toBe('');
  expect(useChatStore.getState().chats[tabId]?.waiting).toEqual([]);
});

it('goes after a summary that is in the box already', async () => {
  const opened = startFresh(tabId, 'What we did so far') ?? '';
  setDraftText(opened, takeHandover(opened)?.text ?? '');
  await vi.waitFor(() =>
    expect(readDraft(opened).text).toBe('What we did so far\n\nthen the tests\nand the docs'),
  );
});

it('leaves a text that does not fit beside the summary where it was', async () => {
  const long = 'x'.repeat(MAX_PROMPT_CHARS - 100);
  setDraftText(tabId, long);
  const opened = startFresh(tabId, 'What we did so far') ?? '';
  await vi.waitFor(() => expect(readDraft(tabId).text.endsWith('x')).toBe(true));
  await vi.waitFor(() => expect(readDraft(tabId).text.startsWith('then the tests')).toBe(true));
  expect(readDraft(opened).text).toBe('');
});
