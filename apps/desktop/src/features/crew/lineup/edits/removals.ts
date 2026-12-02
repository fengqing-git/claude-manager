// Taking a card out, with a moment to take that back: the card goes from the page at once, and the
// daemon hears of it once the moment is over, so 「復原」 brings back the same card, its tasks and
// its picture included.
import { withoutMember } from './memberPatch';
import { showOverlay } from './overlays';
import { type ProjectEdits, type Refuse, settle } from './projectEdits';

/** A little less than its toast shows. */
export const UNDO_MS = 8000;

interface Removal {
  timer: number;
  commit: () => void;
}

const pending = new Map<string, Removal>();

export function startRemoval(
  edits: ProjectEdits,
  project: string,
  member: string,
  refuse: Refuse,
  onSettled: () => void,
): { undo: () => void } {
  const key = `${project}:${member}`;
  edits.drop(member);
  const overlay = showOverlay(project, (shown) => withoutMember(shown, member));
  const commit = () => {
    const removal = pending.get(key);
    if (!removal) return;
    pending.delete(key);
    window.clearTimeout(removal.timer);
    onSettled();
    void edits
      .send(
        'crew.removeMember',
        (current) =>
          current.members.some((each) => each.id === member) ? { project, member } : null,
        refuse,
      )
      .then(() => settle(overlay));
  };
  pending.set(key, { timer: window.setTimeout(commit, UNDO_MS), commit });
  return {
    undo() {
      const removal = pending.get(key);
      if (!removal) return;
      pending.delete(key);
      window.clearTimeout(removal.timer);
      settle(overlay);
    },
  };
}

/** Every removal still waiting, done now: the window is going. */
export function commitRemovals(): void {
  for (const { commit } of [...pending.values()]) commit();
}

if (typeof window !== 'undefined') window.addEventListener('pagehide', commitRemovals);
