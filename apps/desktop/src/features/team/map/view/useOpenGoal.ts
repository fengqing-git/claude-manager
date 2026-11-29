import { useCallback, useEffect, useState } from 'react';
import { FINISHED_GROUP, type MapGoal } from '../mapModel';

/** How long the pills of a goal no longer open stay mounted: as long as they take to fade. */
const PILL_LINGER_MS = 900;

/**
 * Which goal is open as a mind map, whether its ended tasks are unfolded, and whether the
 * finished goals are shown one by one. A goal that leaves the map closes with it.
 */
export function useOpenGoal(goals: readonly MapGoal[]) {
  const [expanded, setExpanded] = useState<string | null>(null);
  const [pillGoals, setPillGoals] = useState<string[]>([]);
  const [showEnded, setShowEnded] = useState(false);
  const [showFinished, setShowFinished] = useState(false);
  const open = expanded && goals.some((goal) => goal.key === expanded) ? expanded : null;

  useEffect(() => {
    if (expanded && !open) {
      setExpanded(null);
      setShowEnded(false);
    }
  }, [expanded, open]);

  // Pills of a goal no longer open go once they have faded out.
  useEffect(() => {
    const timer = window.setTimeout(() => setPillGoals(open ? [open] : []), PILL_LINGER_MS);
    return () => window.clearTimeout(timer);
  }, [open]);

  const openGoal = useCallback((key: string) => {
    setExpanded(key);
    setShowEnded(false);
    setPillGoals((previous) => [key, ...previous.filter((other) => other !== key)].slice(0, 2));
  }, []);
  const collapse = useCallback(() => {
    setExpanded(null);
    setShowEnded(false);
  }, []);
  const toggleGoal = useCallback(
    (key: string) => {
      if (key === FINISHED_GROUP) setShowFinished((shown) => !shown);
      else if (key === open) collapse();
      else openGoal(key);
    },
    [open, collapse, openGoal],
  );
  const toggleEnded = useCallback(() => setShowEnded((shown) => !shown), []);

  return { open, pillGoals, showEnded, showFinished, collapse, toggleGoal, toggleEnded };
}
