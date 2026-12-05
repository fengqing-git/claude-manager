import { useState } from 'react';
import { extended, NOTHING_SELECTED, type Selection, toggled, withMany } from '../model/selection';

export interface RailSelection {
  /** Picking tasks: a press on a row selects it instead of opening it. */
  isOn: boolean;
  ids: ReadonlySet<string>;
  start: () => void;
  stop: () => void;
  /** A press on a task's row; with Shift, everything up to it from the last press. */
  press: (task: string, isRange: boolean) => void;
  /** Shift with an arrow: from where the keyboard stood to where it goes. */
  reach: (from: string, task: string) => void;
  setMany: (tasks: readonly string[], isSelected: boolean) => void;
  /** Lets go of tasks that were dealt with; with none left, picking ends. */
  drop: (tasks: readonly string[]) => void;
}

/** `order` reads the tasks on screen, top to bottom, when a range is wanted. */
export function useRailSelection(order: () => readonly string[]): RailSelection {
  const [selection, setSelection] = useState<Selection | null>(null);
  const change = (step: (known: Selection) => Selection) =>
    setSelection((known) => step(known ?? NOTHING_SELECTED));
  return {
    isOn: selection !== null,
    ids: selection?.ids ?? NOTHING_SELECTED.ids,
    start: () => change((known) => known),
    stop: () => setSelection(null),
    press: (task, isRange) =>
      change((known) => (isRange ? extended(known, task, order()) : toggled(known, task))),
    reach: (from, task) => change((known) => extended(known, task, order(), known.anchor ?? from)),
    setMany: (tasks, isSelected) => change((known) => withMany(known, tasks, isSelected)),
    drop: (tasks) =>
      setSelection((known) => {
        if (known === null || tasks.length === 0) return known;
        const next = withMany(known, tasks, false);
        return next.ids.size === 0 ? null : next;
      }),
  };
}
