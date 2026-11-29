import { create } from 'zustand';

/** What a slider shows while it is dragged, before the preference is saved on release. */
export interface WallpaperDraft {
  dim?: number;
  blur?: number;
}

interface DraftStore {
  draft: WallpaperDraft;
  preview: (change: WallpaperDraft) => void;
  /** Forgets a saved value, unless the slider has moved on since. */
  settle: (key: keyof WallpaperDraft, saved: number) => void;
}

/** This window's own preview: other windows follow once the change is saved. */
export const useWallpaperDraft = create<DraftStore>((set) => ({
  draft: {},
  preview: (change) => set(({ draft }) => ({ draft: { ...draft, ...change } })),
  settle: (key, saved) =>
    set(({ draft }) => {
      if (draft[key] !== saved) return { draft };
      const { [key]: _saved, ...rest } = draft;
      return { draft: rest };
    }),
}));
