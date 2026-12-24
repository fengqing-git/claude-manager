import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { forgetDeletedSession } from '@/features/terminal/conversationActions';
import { closeTab } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { MAX_PROMPT_CHARS, type PendingFile, type PendingImage } from '../composerFiles';
import { walkUp } from '../promptHistory/promptWalk';
import {
  addDraftFiles,
  addDraftImages,
  EMPTY_DRAFT,
  readDraft,
  restoreDraft,
  setDraftText,
} from './draftStore';
import { isDraftKept, useKeptDrafts } from './keptDrafts';

const released = vi.hoisted(() => [] as string[]);

vi.mock('../kit/imageBlobs', () => ({
  releaseImage: (url: string) => released.push(url),
}));
vi.mock('@/features/terminal/terminalRegistry', () => ({ disposeTerminal: vi.fn() }));
vi.mock('../promptHistory/historyPages', () => ({
  loadPage: async () => ({ prompts: ['Sent long ago'] }),
}));

const session = (n: number) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;
const SESSION = session(1);
const IMAGE: PendingImage = {
  id: 'shot',
  ext: 'png',
  preview: 'blob:shot',
  file: new Blob(['shot'], { type: 'image/png' }),
};
const FILE: PendingFile = { id: 'notes', name: 'notes.pdf', file: new Blob(['notes']) };

const store = () => useTerminalStore.getState();
const open = (options: { resume?: string; fork?: boolean }) =>
  store().openTab(1, 'claude', '/work/app', { chat: true, ...options });

/** ↑ in the tab's box: the last message sent shows in it. */
async function recall(tabId: string) {
  walkUp(tabId, (text) => setDraftText(tabId, text));
  await vi.waitFor(() => expect(readDraft(tabId).text).toBe('Sent long ago'));
}

beforeEach(() => {
  released.length = 0;
});
afterEach(() => {
  store().closeAll();
  useKeptDrafts.setState({ texts: {} });
  localStorage.removeItem('cm:kept-drafts');
});

describe('what was left unsent as a conversation closed', () => {
  it('is in its box when it is opened again, once', () => {
    const closed = open({ resume: SESSION });
    setDraftText(closed, 'One more thing');
    addDraftImages(closed, [IMAGE]);
    addDraftFiles(closed, [FILE]);
    closeTab(closed);
    expect(readDraft(closed)).toBe(EMPTY_DRAFT);
    const elsewhere = open({ resume: session(2) });
    expect(readDraft(elsewhere)).toBe(EMPTY_DRAFT);
    const again = open({ resume: SESSION });
    expect(readDraft(again)).toEqual({ text: 'One more thing', images: [IMAGE], files: [FILE] });
    expect(released).toEqual([]);
    setDraftText(again, '');
    const other = open({ resume: SESSION });
    expect(readDraft(other)).toBe(EMPTY_DRAFT);
  });

  it('knows of a message that may have gone, for when it is sent again', () => {
    const closed = open({ resume: SESSION });
    const own = { text: 'One more thing', images: [], files: [] };
    const unsure = { key: 'send-1', sent: 'One more thing', at: 1, epoch: 'epoch1', ...own };
    restoreDraft(closed, { ...own, unsure });
    closeTab(closed);
    expect(readDraft(open({ resume: SESSION })).unsure).toBe(unsure);
  });

  it('is what was being written, not the old message ↑ brought up over it', async () => {
    const closed = open({ resume: SESSION });
    setDraftText(closed, 'Half written');
    addDraftImages(closed, [IMAGE]);
    await recall(closed);
    closeTab(closed);
    const again = open({ resume: SESSION });
    expect(readDraft(again)).toEqual({ text: 'Half written', images: [IMAGE], files: [] });
    expect(released).toEqual([]);
    const other = open({ resume: session(2) });
    await recall(other);
    closeTab(other);
    expect(readDraft(open({ resume: session(2) }))).toBe(EMPTY_DRAFT);
  });

  it('is the old message as well once it was changed', async () => {
    const closed = open({ resume: SESSION });
    setDraftText(closed, 'Half written');
    await recall(closed);
    setDraftText(closed, 'Sent long ago, and more');
    closeTab(closed);
    const again = open({ resume: SESSION });
    expect(readDraft(again).text).toBe('Half written\nSent long ago, and more');
  });

  it('waits for the conversation itself, not for a copy of it', () => {
    const closed = open({ resume: SESSION });
    setDraftText(closed, 'For the original');
    closeTab(closed);
    expect(readDraft(open({ resume: SESSION, fork: true }))).toBe(EMPTY_DRAFT);
    expect(readDraft(open({ resume: SESSION })).text).toBe('For the original');
  });

  it('goes with a new conversation nothing was said in, which cannot be opened again', () => {
    const blank = open({});
    expect(isDraftKept(blank)).toBe(false);
    expect(isDraftKept(open({ resume: SESSION }))).toBe(true);
    setDraftText(blank, 'Never sent');
    closeTab(blank);
    expect(useKeptDrafts.getState().texts).toEqual({});
  });

  it('goes when the conversation is deleted, its pictures too', () => {
    const closed = open({ resume: SESSION });
    setDraftText(closed, 'Not any more');
    addDraftImages(closed, [IMAGE]);
    closeTab(closed);
    forgetDeletedSession(SESSION);
    expect(released).toEqual(['blob:shot']);
    expect(readDraft(open({ resume: SESSION }))).toBe(EMPTY_DRAFT);
  });

  it('outlives the app, its words alone, for the 50 conversations closed last', async () => {
    for (let n = 1; n <= 51; n += 1) {
      const closed = open({ resume: session(n) });
      setDraftText(closed, `Draft ${n}`);
      closeTab(closed);
    }
    const saved = localStorage.getItem('cm:kept-drafts') ?? '';
    useKeptDrafts.setState({ texts: {} });
    localStorage.setItem('cm:kept-drafts', saved);
    await useKeptDrafts.persist.rehydrate();
    const { texts } = useKeptDrafts.getState();
    expect(Object.keys(texts)).toHaveLength(50);
    expect(texts[session(1)]).toBeUndefined();
    expect(readDraft(open({ resume: session(51) })).text).toBe('Draft 51');
  });

  it('outlives the app whole, though longer than a message may be', async () => {
    const closed = open({ resume: SESSION });
    const text = 'x'.repeat(MAX_PROMPT_CHARS + 10);
    restoreDraft(closed, { text, images: [], files: [] });
    closeTab(closed);
    await useKeptDrafts.persist.rehydrate();
    expect(readDraft(open({ resume: SESSION })).text).toHaveLength(text.length);
  });

  it('leaves out one too long for the room left, not the shorter ones before it', () => {
    const lengths = [10, 200_000, 200_000, 200_000];
    for (const [n, length] of lengths.entries()) {
      const closed = open({ resume: session(n + 1) });
      setDraftText(closed, 'x'.repeat(length));
      closeTab(closed);
    }
    const kept = Object.keys(useKeptDrafts.getState().texts);
    expect(kept).toEqual([session(1), session(3), session(4)]);
  });

  it('takes nothing from storage that it did not write', async () => {
    const texts = { [SESSION]: 'kept', 'not-a-session': 'x', [session(2)]: 7, [session(3)]: '' };
    localStorage.setItem('cm:kept-drafts', JSON.stringify({ state: { texts }, version: 0 }));
    await useKeptDrafts.persist.rehydrate();
    expect(useKeptDrafts.getState().texts).toEqual({ [SESSION]: 'kept' });
  });
});
