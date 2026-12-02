// A sub-session across a relaunch, on a stand-in for the daemon: it comes back under its
// conversation, and a report that waited for the conversation to be free goes once it is, after
// the app came back, once.
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { forgetChat } from '@/features/claudeChat/chatTabs';
import { readDraft, setDraftText } from '@/features/claudeChat/draft/draftStore';
import { fakeSeam } from '@/features/claudeChat/hosting/hostTestKit';
import { restoreHost } from '@/features/claudeChat/hosting/restoreChat';
import { installHostSeam } from '@/features/claudeChat/hostSeam';
import { startAsked } from '@/features/claudeChat/subSession/subSessionActions';
import { REPORT_HEAD } from '@/features/claudeChat/subSession/subSessionModel';
import {
  CWD,
  chat,
  childOf,
  pass,
  playSubSessions,
  SLOT,
  startCard,
  terminal,
  userTexts,
} from '@/features/claudeChat/subSession/subSessionTestPlay';
import { daemonRecordOf } from '@/features/claudeChat/viewer/daemonRecord';
import { freshHost } from '@/features/claudeChat/viewer/daemonTestKit';
import { INSTANCE } from '@/features/claudeChat/viewer/fixtures/daemonLog';
import { releaseChatHost } from './chatHosts';

vi.mock('./terminalRegistry', () => ({
  disposeTerminal: (tabId: string) => forgetChat(tabId),
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
  terminalSizeOf: () => null,
}));

const play = playSubSessions();
let uninstall = () => {};

beforeEach(() => play.setUp());
afterEach(async () => {
  uninstall();
  await play.tearDown();
});

const reports = (tabId: string) => userTexts(tabId).filter((text) => text.startsWith(REPORT_HEAD));

it('comes back under its conversation, and its waiting report goes once, after', async () => {
  const parent = await play.openParent();
  await play.say(parent, 'Split the docs off.');
  await play.askStart(parent, { title: 'Docs', prompt: 'Write the docs.' });
  startAsked(parent, startCard(parent)?.id ?? '');
  const child = childOf(parent);
  if (!child) throw new Error('no sub-session opened');
  await play.endTurn(parent);
  // The parent is being written in: the report waits for its box to be free.
  setDraftText(parent, '先等一下');
  await play.connect(child.id);
  await pass(1500);
  expect(userTexts(child.id)[0]?.startsWith('Docs')).toBe(true);
  await play.endTurn(child.id, 'The docs are written.');
  await pass(3000);
  expect(reports(parent)).toEqual([]);

  // The app quits: what the parent's host keeps of it is its record; the rest goes.
  const kept = daemonRecordOf(parent, chat(parent));
  const parentSession = chat(parent).sessionId ?? '';
  const childSession = chat(child.id).sessionId ?? '';
  for (const tabId of Object.keys(terminal().tabs)) {
    forgetChat(tabId);
    releaseChatHost(tabId);
  }
  terminal().closeAll();
  await pass(500);

  // It comes back: the tabs are put back from their hosts, the parent's record with it.
  const side = fakeSeam(play.client() as never, '0.1.0');
  uninstall = installHostSeam(side.seam);
  const again = terminal().openTab(SLOT, 'claude', CWD, { chat: true, resume: parentSession });
  const back = terminal().openTab(SLOT, 'claude', CWD, { chat: true, resume: childSession });
  side.records.set(again, kept);
  restoreHost(again, { ...freshHost('kept-parent', INSTANCE, CWD), engine: 'daemon' });
  expect(readDraft(again).text).toBe('先等一下');
  await play.reattach(again, parentSession);
  await play.reattach(back, childSession);
  expect(terminal().tabs[back]?.parent).toBe(again);
  await pass(3000);
  expect(reports(again)).toEqual([]);

  setDraftText(again, '');
  await pass(1500);
  expect(reports(again)).toHaveLength(1);
  expect(reports(again)[0]).toContain('"Docs" (id');
  // Answered, the conversation is free again, and nothing more goes in.
  await play.idle(again);
  await pass(5000);
  expect(reports(again)).toHaveLength(1);
});
