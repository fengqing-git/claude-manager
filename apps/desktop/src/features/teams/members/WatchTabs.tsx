import { type KeyboardEvent, useRef } from 'react';
import styles from './WatchTabs.module.css';

export interface WatchItem {
  id: string;
  label: string;
}

const STEPS: Record<string, number> = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };

/**
 * What a member works on at once, when more than one: each running task and each goal it leads,
 * as small tabs over the live view. The arrows move between them, Home and End to either end.
 */
export function WatchTabs({
  label,
  items,
  selected,
  panel,
  onSelect,
}: {
  label: string;
  items: readonly WatchItem[];
  selected: string | undefined;
  /** The id of what the tabs show. */
  panel: string;
  onSelect: (id: string) => void;
}) {
  const list = useRef<HTMLDivElement>(null);
  const shown = items.findIndex((item) => item.id === selected);
  const move = (event: KeyboardEvent<HTMLDivElement>) => {
    const at = Math.max(shown, 0);
    const next =
      event.key === 'Home'
        ? 0
        : event.key === 'End'
          ? items.length - 1
          : event.key in STEPS
            ? (at + (STEPS[event.key] ?? 0) + items.length) % items.length
            : null;
    if (next === null) return;
    event.preventDefault();
    const item = items[next];
    if (!item) return;
    onSelect(item.id);
    list.current?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[next]?.focus();
  };
  return (
    <div ref={list} role="tablist" aria-label={label} className={styles.tabs} onKeyDown={move}>
      {items.map((item, index) => {
        const isSelected = index === Math.max(shown, 0);
        return (
          <button
            key={item.id}
            type="button"
            role="tab"
            aria-selected={isSelected}
            aria-controls={panel}
            tabIndex={isSelected ? 0 : -1}
            className={styles.tab}
            title={item.label}
            onClick={() => onSelect(item.id)}
          >
            {item.label}
          </button>
        );
      })}
    </div>
  );
}
