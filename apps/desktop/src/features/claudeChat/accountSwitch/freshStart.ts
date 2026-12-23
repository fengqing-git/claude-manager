import { useTerminalStore } from '@/features/terminal/terminalStore';
import { joinDraft, leaveHandover } from '../branch/handover';
import { MAX_PROMPT_CHARS } from '../composerFiles';
import {
  addDraftFiles,
  addDraftImages,
  readDraft,
  restoreDraft,
  setDraftText,
  takeDraft,
} from '../draft/draftStore';
import { engineOption } from '../engine/engineControl';
import { bringAllBack } from '../viewer/daemonQueue';
import { launchForSession } from '../worktree/worktreeLaunch';
import { MAX_SUMMARY_CHARS } from './handoverSummary';

/**
 * What waited in the old tab's conversation and what was typed in its box go after the summary in
 * the new one's, unsent. Where not all of the text fits, it stays in the old tab's box.
 */
async function moveWords(from: string, to: string): Promise<void> {
  await bringAllBack(from);
  if (!useTerminalStore.getState().tabs[to]) return;
  const draft = takeDraft(from);
  const text = joinDraft(readDraft(to).text, draft.text);
  if (text.length + MAX_SUMMARY_CHARS > MAX_PROMPT_CHARS) {
    restoreDraft(from, draft);
    return;
  }
  setDraftText(to, text);
  addDraftImages(to, draft.images);
  addDraftFiles(to, draft.files);
}

/**
 * Opens a new conversation beside the tab, in its account and folder and with its sign-in, with
 * `text` waiting in the box, unsent: a fresh session, which no other account started.
 */
export function startFresh(tabId: string, text: string): string | null {
  const terminal = useTerminalStore.getState();
  const tab = terminal.tabs[tabId];
  if (!tab) return null;
  const opened = terminal.openTab(tab.slot, 'claude', tab.cwd, {
    chat: true,
    after: tabId,
    ...launchForSession(tabId),
    ...engineOption(tabId),
  });
  leaveHandover(opened, { text, saved: null, waiting: [], files: [] });
  void moveWords(tabId, opened);
  return opened;
}
