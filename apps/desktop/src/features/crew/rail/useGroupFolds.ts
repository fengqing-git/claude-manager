import { useState } from 'react';
import { placeOf, rememberPlace } from '../placeMemory';

/** A group of this many tasks or fewer starts open; a longer one starts as its count. */
export const OPEN_UP_TO = 5;

/** How each group started in this run of the app, so none folds while the person looks. */
const started = new Map<string, boolean>();

export interface GroupFolds {
  /** Open as the person left it, else as it started, by its `size` when first shown. */
  isOpen: (key: string, size: number) => boolean;
  setOpen: (key: string, isOpen: boolean) => void;
}

/**
 * Which of the rail's groups are open: what the person folds or unfolds is kept by project.
 * `view` is the list shown (its grouping and filters), which decides how a group starts.
 */
export function useGroupFolds(project: string, view: string): GroupFolds {
  const [chosen, setChosen] = useState(() => placeOf(project)?.groups ?? {});
  return {
    isOpen(key, size) {
      const own = chosen[key];
      if (own !== undefined) return own;
      const id = `${project}/${view}/${key}`;
      const known = started.get(id);
      if (known !== undefined) return known;
      started.set(id, size <= OPEN_UP_TO);
      return size <= OPEN_UP_TO;
    },
    setOpen(key, isOpen) {
      const groups = { ...chosen, [key]: isOpen };
      setChosen(groups);
      rememberPlace(project, { groups });
    },
  };
}
