import { afterEach, describe, expect, it, vi } from 'vitest';
import { forgetChat } from '@/features/claudeChat/chatTabs';
import type { PendingFile, PendingImage } from '@/features/claudeChat/composerFiles';
import {
  addDraftFiles,
  addDraftImages,
  EMPTY_DRAFT,
  readDraft,
  setDraftText,
  useDraftStore,
} from '@/features/claudeChat/draft/draftStore';
import { walkUp } from '@/features/claudeChat/promptHistory/promptWalk';
import { holdChatHost, resetChatHosts } from './chatHosts';
import {
  duplicateConversation,
  forgetDeletedSession,
  resumeConversation,
} from './conversationActions';
import { fakeClient, liveHost } from './heldTestKit';
import { resetHostRecords } from './hostRecord';
import { releaseLeftHosts } from './leftHosts';
import { closeTab } from './tabActions';
import { useTerminalStore } from './terminalStore';

const released = vi.hoisted(() => [] as string[]);
const disposed = vi.hoisted(() => [] as string[]);

vi.mock('@/features/claudeChat/kit/imageBlobs', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/kit/imageBlobs')>()),
  releaseImage: (url: string) => released.push(url),
}));
vi.mock('@/features/claudeChat/promptHistory/historyPages', () => ({
  loadPage: async () => ({ prompts: ['Sent long ago'] }),
}));
// A closed tab's terminal goes, and with it what was kept for the tab, its box among them.
vi.mock('./terminalRegistry', () => ({
  disposeTerminal: (tabId: string) => {
    disposed.push(tabId);
    forgetChat(tabId);
  },
}));

const SESSION = '11111111-2222-4333-8444-555555555555';
const IMAGE: PendingImage = {
  id: 'shot',
  ext: 'png',
  preview: 'blob:shot',
  file: new Blob(['shot'], { type: 'image/png' }),
};
const FILE: PendingFile = { id: 'notes', name: 'notes.pdf', file: new Blob(['notes']) };

const terminal = () => useTerminalStore.getState();

afterEach(() => {
  released.length = 0;
  disposed.length = 0;
  terminal().closeAll();
  useDraftStore.setState({ drafts: {} });
  resetHostRecords();
  resetChatHosts();
});

describe('an ended conversation taken up again', () => {
  it('brings what was left unsent in its box to the tab that takes it up', async () => {
    const ended = terminal().openTab(1, 'claude', '/work', { chat: true, resume: SESSION });
    terminal().updateTab(ended, { phase: 'exited' });
    setDraftText(ended, 'One more thing about the tests');
    addDraftImages(ended, [IMAGE]);
    addDraftFiles(ended, [FILE]);
    const taken = resumeConversation(ended, SESSION) ?? '';
    await vi.waitFor(() => expect(disposed).toEqual([ended]));
    expect(terminal().tabs[ended]).toBeUndefined();
    expect(terminal().tabs[taken]).toMatchObject({ resume: SESSION, chat: true });
    expect(readDraft(taken)).toEqual({
      text: 'One more thing about the tests',
      images: [IMAGE],
      files: [FILE],
    });
    expect(readDraft(ended)).toBe(EMPTY_DRAFT);
    // The preview is the new tab's now, then the conversation's: it goes with that one alone.
    expect(released).toEqual([]);
    closeTab(taken);
    await vi.waitFor(() => expect(disposed).toEqual([ended, taken]));
    expect(released).toEqual([]);
    forgetDeletedSession(SESSION);
    expect(released).toEqual(['blob:shot']);
  });

  it('brings what was being written, not the old message ↑ brought up over it', async () => {
    const ended = terminal().openTab(1, 'claude', '/work', { chat: true, resume: SESSION });
    terminal().updateTab(ended, { phase: 'exited' });
    setDraftText(ended, 'Half written');
    addDraftImages(ended, [IMAGE]);
    walkUp(ended, (text) => setDraftText(ended, text));
    await vi.waitFor(() => expect(readDraft(ended).text).toBe('Sent long ago'));
    const taken = resumeConversation(ended, SESSION) ?? '';
    expect(readDraft(taken)).toEqual({ text: 'Half written', images: [IMAGE], files: [] });
    await vi.waitFor(() => expect(disposed).toEqual([ended]));
    expect(released).toEqual([]);
  });

  it('comes back out of sight, one of many, without moving the screen or the keyboard', () => {
    const ended = terminal().openTab(1, 'claude', '/work', { chat: true, resume: SESSION });
    terminal().updateTab(ended, { phase: 'exited' });
    const shown = terminal().openTab(1, 'shell', '/work');
    const taken = resumeConversation(ended, SESSION, { isBackground: true }) ?? '';
    expect(terminal().active[1]).toBe(shown);
    expect(terminal().tabs[taken]).toMatchObject({ resume: SESSION, isBackground: true });
  });

  it('shows, one of many or not, where the ended one was on screen', async () => {
    const ended = terminal().openTab(1, 'claude', '/work', { chat: true, resume: SESSION });
    terminal().updateTab(ended, { phase: 'exited' });
    const taken = resumeConversation(ended, SESSION, { isBackground: true }) ?? '';
    expect(terminal().active[1]).toBe(taken);
    expect(terminal().tabs[taken]?.isBackground).toBeUndefined();
    await vi.waitFor(() => expect(disposed).toContain(ended));
  });

  it('leaves the host it ran in, and what waits there, for that tab to take up', async () => {
    const { client } = fakeClient();
    const ended = terminal().openTab(1, 'claude', '/work', { chat: true, resume: SESSION });
    terminal().updateTab(ended, { phase: 'exited' });
    const chat = { instance: 'work', session: SESSION };
    const state = { kind: 'ended', endedBy: 'daemon_restarted' } as const;
    holdChatHost(ended, liveHost({ id: ended }, { state, engine: 'daemon', chat }), client);
    const ends = () => client.call.mock.calls.filter(([method]) => method === 'chatHost.end');
    const taken = resumeConversation(ended, SESSION) ?? '';
    await vi.waitFor(() => expect(disposed).toEqual([ended]));
    expect(terminal().tabs[ended]).toBeUndefined();
    expect(ends()).toEqual([]);
    releaseLeftHosts(taken);
    await vi.waitFor(() => expect(ends()).toEqual([['chatHost.end', { host: `host-${ended}` }]]));
  });
});

describe('a copy of a conversation', () => {
  it('works with another sign-in only when that was chosen for it', () => {
    const original = terminal().openTab(1, 'claude', '/work', { chat: true, resume: SESSION });
    const copy = duplicateConversation(original, SESSION) ?? '';
    expect(terminal().tabs[copy]).toMatchObject({ resume: SESSION, fork: true });
    expect(terminal().tabs[copy]?.engine).toBeUndefined();
    const chosen = duplicateConversation(original, SESSION, 'desktop') ?? '';
    expect(terminal().tabs[chosen]).toMatchObject({ fork: true, engine: 'desktop' });
    expect(terminal().tabs[original]?.engine).toBeUndefined();
  });
});
