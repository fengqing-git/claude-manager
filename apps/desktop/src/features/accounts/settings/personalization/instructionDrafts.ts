import { create } from 'zustand';
import type { ClaudeInstructions, InstanceId } from '@/ipc/types';

/** Unsaved edits to an account's CLAUDE.md, and the version of the file they started from. */
export interface InstructionDraft {
  base: ClaudeInstructions;
  text: string;
}

interface DraftStore {
  drafts: Partial<Record<InstanceId, InstructionDraft>>;
  set: (instance: InstanceId, draft: InstructionDraft | null) => void;
}

/**
 * Kept in memory for as long as the app runs, so switching sections or closing the settings
 * sheet never throws an edit away. Never written to disk: the file lives in Linux.
 */
export const useInstructionDrafts = create<DraftStore>((set) => ({
  drafts: {},
  set: (instance, draft) =>
    set(({ drafts }) => {
      const next = { ...drafts };
      if (draft) next[instance] = draft;
      else delete next[instance];
      return { drafts: next };
    }),
}));

/** The text a textarea holds for this content: line breaks as `\n`, as browsers keep them. */
export function editable(content: string): string {
  return content.replace(/\r\n?/g, '\n');
}
