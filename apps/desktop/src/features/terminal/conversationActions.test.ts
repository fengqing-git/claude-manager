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
import { resumeConversation } from './conversationActions';
import { closeTab } from './tabActions';
import { useTerminalStore } from './terminalStore';

const released = vi.hoisted(() => [] as string[]);
const disposed = vi.hoisted(() => [] as string[]);

vi.mock('@/features/claudeChat/kit/imageBlobs', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/kit/imageBlobs')>()),
  releaseImage: (url: string) => released.push(url),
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
    // The preview is the new tab's now: it goes when that tab does, not with the old one.
    expect(released).toEqual([]);
    closeTab(taken);
    await vi.waitFor(() => expect(released).toEqual(['blob:shot']));
  });
});
