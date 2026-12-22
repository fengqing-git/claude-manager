// What the goals beside the open one have for the person: one asks for them, or one finished and
// was not opened since. Which finish of each goal they have seen is kept in this window's storage;
// what was finished when a project was first looked at is not news.
import { useEffect, useMemo } from 'react';
import { create } from 'zustand';
import type { PanelSignal } from '@/features/terminal/PanelToggleButton';
import type { CrewGoal } from '@/ipc/types';
import { asksYou, groupOf, isDelivered } from './goalGroups';

const KEY = 'cm:crew-goals-seen';
const MAX_PROJECTS = 50;

/** By goal, the finish of it the person has seen (`finishOf`). */
type Finishes = Readonly<Record<string, string>>;
type Seen = Readonly<Record<string, Finishes>>;

function read(): Seen {
  let parsed: unknown;
  try {
    parsed = JSON.parse(localStorage.getItem(KEY) ?? '{}');
  } catch {
    return {};
  }
  if (typeof parsed !== 'object' || parsed === null) return {};
  const seen: Record<string, Finishes> = {};
  for (const [project, goals] of Object.entries(parsed)) {
    if (typeof goals !== 'object' || goals === null) continue;
    seen[project] = Object.fromEntries(
      Object.entries(goals).filter(
        (entry): entry is [string, string] => typeof entry[1] === 'string',
      ),
    );
  }
  return seen;
}

const useSeen = create<{ seen: Seen }>()(() => ({ seen: read() }));

function keep(seen: Seen): void {
  useSeen.setState({ seen });
  try {
    localStorage.setItem(KEY, JSON.stringify(seen));
  } catch {
    // Only the dots are lost.
  }
}

/** Tells one finish of a goal from its next; null while it is not finished. */
function finishOf(goal: CrewGoal, isHandedIn: boolean): string | null {
  if (!isDelivered(goal, isHandedIn)) return null;
  return goal.landing?.at ?? `${goal.counts.closed}`;
}

/** Takes the open goal as seen, and at the first look at a project whatever is finished in it. */
function note(
  project: string,
  goals: readonly CrewGoal[],
  isHandedIn: boolean,
  open: string | undefined,
): void {
  const { [project]: before, ...others } = useSeen.getState().seen;
  const after: Record<string, string> = {};
  for (const goal of goals) {
    const finish = finishOf(goal, isHandedIn);
    const isKnown = finish !== null && (before === undefined || goal.id === open);
    const seen = isKnown ? finish : before?.[goal.id];
    if (seen !== undefined) after[goal.id] = seen;
  }
  if (before && JSON.stringify(before) === JSON.stringify(after)) return;
  keep(
    Object.fromEntries([...Object.entries(others), [project, after] as const].slice(-MAX_PROJECTS)),
  );
}

export interface GoalNews {
  /** The finished goals not opened since. */
  unseen: ReadonlySet<string>;
  /** What the goals beside the open one ask for most. */
  signal: PanelSignal | null;
}

export function useGoalNews({
  project,
  goals,
  isHandedIn,
  open,
}: {
  project: string;
  /** Undefined while they are read. */
  goals: readonly CrewGoal[] | undefined;
  isHandedIn: boolean;
  /** The goal in the middle. */
  open: string | undefined;
}): GoalNews {
  const seen = useSeen((state) => state.seen[project]);
  useEffect(() => {
    if (goals) note(project, goals, isHandedIn, open);
  }, [project, goals, isHandedIn, open]);
  return useMemo(() => {
    const others = (goals ?? []).filter((goal) => goal.id !== open);
    const unseen = new Set<string>();
    for (const goal of others) {
      const finish = finishOf(goal, isHandedIn);
      // Where nothing lands, its lead may only be between two tasks until its program ends.
      const isOver = !isHandedIn || groupOf(goal, isHandedIn) === 'done';
      if (seen && isOver && finish !== null && seen[goal.id] !== finish) unseen.add(goal.id);
    }
    const signal = others.some(asksYou) ? 'waiting' : unseen.size > 0 ? 'unseen' : null;
    return { unseen, signal };
  }, [goals, seen, isHandedIn, open]);
}

/** For tests: as before any project was looked at. */
export function resetGoalNews(): void {
  keep({});
}
