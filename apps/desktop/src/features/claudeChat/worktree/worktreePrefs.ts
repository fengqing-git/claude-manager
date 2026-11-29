import { create } from 'zustand';
import { createJSONStorage, persist } from 'zustand/middleware';

const MAX_REMEMBERED = 200;

interface WorktreePrefs {
  /** Whether a new conversation in a folder starts in a worktree; the latest choice comes last. */
  folders: Record<string, boolean>;
  /** Repositories whose ignore reminder was answered; the latest comes last. */
  askedRoots: string[];
  rememberSwitch(folder: string, isOn: boolean): void;
  rememberAsked(root: string): void;
}

/** What the person chose about worktrees, kept across launches. */
export const useWorktreePrefs = create<WorktreePrefs>()(
  persist(
    (set) => ({
      folders: {},
      askedRoots: [],
      rememberSwitch(folder, isOn) {
        set((state) => {
          const { [folder]: _previous, ...others } = state.folders;
          const entries = [...Object.entries(others), [folder, isOn] as const];
          return { folders: Object.fromEntries(entries.slice(-MAX_REMEMBERED)) };
        });
      },
      rememberAsked(root) {
        set((state) => ({
          askedRoots: [...state.askedRoots.filter((other) => other !== root), root].slice(
            -MAX_REMEMBERED,
          ),
        }));
      },
    }),
    {
      name: 'cm:worktree',
      storage: createJSONStorage(() => localStorage),
      partialize: (state) => ({ folders: state.folders, askedRoots: state.askedRoots }),
    },
  ),
);

/** Whether the switch starts on for a folder: what was last chosen there, else off. */
export function isSwitchRemembered(folder: string): boolean {
  return useWorktreePrefs.getState().folders[folder] === true;
}

export function wasAskedToIgnore(root: string): boolean {
  return useWorktreePrefs.getState().askedRoots.includes(root);
}
