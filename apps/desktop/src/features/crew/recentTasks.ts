// The tasks looked at last in each project, newest first, while the app runs: the switcher over a
// task's conversation goes back to them.
import { create } from 'zustand';

const MAX_RECENT = 8;
const NONE: readonly string[] = [];

const useRecents = create<{ recents: Readonly<Record<string, readonly string[]>> }>()(() => ({
  recents: {},
}));

export function noteRecent(project: string, task: string): void {
  useRecents.setState((state) => {
    const known = state.recents[project] ?? NONE;
    if (known[0] === task) return state;
    const next = [task, ...known.filter((each) => each !== task)].slice(0, MAX_RECENT);
    return { recents: { ...state.recents, [project]: next } };
  });
}

export function useRecentTasks(project: string): readonly string[] {
  return useRecents((state) => state.recents[project] ?? NONE);
}
