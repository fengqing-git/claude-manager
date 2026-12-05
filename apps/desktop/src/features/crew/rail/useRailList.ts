// What of the groups is drawn: which are open, which shared rows, and how far a long one goes.
// The task shown elsewhere (`reveal`) opens its way until the person folds it again.
import { useState } from 'react';
import type { RailGroup } from '../model/rail';
import { entriesOf, GROUP_PAGE, placeIn, type RailEntry } from '../model/railList';
import { useGroupFolds } from './useGroupFolds';

export interface RailList {
  entries: RailEntry[];
  isOpen: (key: string, size: number) => boolean;
  setOpen: (key: string, isOpen: boolean) => void;
  toggleGroup: (group: RailGroup) => void;
  toggleFold: (key: string) => void;
  /** Draws more of a group; answers the key of the first row it adds. */
  more: (group: string) => string | undefined;
}

export function useRailList({
  project,
  view,
  groups,
  reveal,
}: {
  project: string;
  /** The grouping and filters shown, which decide how a group starts. */
  view: string;
  groups: readonly RailGroup[];
  reveal: string | undefined;
}): RailList {
  const folds = useGroupFolds(project, view);
  const [openFolds, setOpenFolds] = useState<ReadonlySet<string>>(new Set());
  const [limits, setLimits] = useState<Readonly<Record<string, number>>>({});
  // The revealed task whose way the person folded again.
  const [dismissed, setDismissed] = useState<string | null>(null);
  const place = reveal && reveal !== dismissed ? placeIn(groups, reveal) : null;

  const isGroupOpen = (group: RailGroup) =>
    place?.group === group.key || folds.isOpen(group.key, group.tasks.length);
  const shownFolds = place?.fold ? new Set([...openFolds, place.fold]) : openFolds;
  const shownLimits =
    place && place.index >= (limits[place.group] ?? GROUP_PAGE)
      ? { ...limits, [place.group]: place.index + 1 }
      : limits;
  const dismiss = () => setDismissed(reveal ?? null);

  return {
    entries: entriesOf(groups, {
      isOpen: isGroupOpen,
      openFolds: shownFolds,
      limits: shownLimits,
    }),
    isOpen: folds.isOpen,
    setOpen: folds.setOpen,
    toggleGroup(group) {
      const isOpen = isGroupOpen(group);
      if (place?.group === group.key) dismiss();
      folds.setOpen(group.key, !isOpen);
    },
    toggleFold(key) {
      const next = new Set(shownFolds);
      if (!next.delete(key)) next.add(key);
      if (place?.fold === key) dismiss();
      setOpenFolds(next);
    },
    more(group) {
      const limit = shownLimits[group] ?? GROUP_PAGE;
      setLimits({ ...shownLimits, [group]: limit + GROUP_PAGE });
      return groups.find((each) => each.key === group)?.rows[limit]?.key;
    },
  };
}
