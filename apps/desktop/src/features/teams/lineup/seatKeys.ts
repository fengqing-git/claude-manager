import type { KeyboardEvent } from 'react';

/**
 * Arrow keys among 陣容's cards: left and right along a lane (or the dock), Home and End to its
 * ends, up and down to the card at the same place in the lane above or below. True when the key
 * moved the focus.
 */
export function moveAmongSeats(
  event: KeyboardEvent<HTMLElement>,
  selector: string,
  row: HTMLElement | null = event.currentTarget,
): boolean {
  if (event.altKey || event.metaKey || event.ctrlKey) return false;
  const current = (event.target as HTMLElement).closest<HTMLElement>(selector);
  if (!current || !row?.contains(current)) return false;
  const items = [...row.querySelectorAll<HTMLElement>(selector)];
  const at = items.indexOf(current);
  let next: HTMLElement | undefined;
  switch (event.key) {
    case 'ArrowRight':
      next = items[at + 1];
      break;
    case 'ArrowLeft':
      next = items[at - 1];
      break;
    case 'Home':
      next = items[0];
      break;
    case 'End':
      next = items.at(-1);
      break;
    case 'ArrowUp':
    case 'ArrowDown': {
      const lanes = [...document.querySelectorAll<HTMLElement>('[data-lane-drop]')];
      const lane = row.closest<HTMLElement>('[data-lane-drop]');
      const step = event.key === 'ArrowDown' ? 1 : -1;
      for (let index = lanes.indexOf(lane as HTMLElement) + step; ; index += step) {
        const other = lanes[index];
        if (!other) break;
        const seats = [...other.querySelectorAll<HTMLElement>(selector)];
        if (seats.length > 0) {
          next = seats[Math.min(at, seats.length - 1)];
          break;
        }
      }
      break;
    }
    default:
      return false;
  }
  if (!next) return false;
  event.preventDefault();
  next.focus();
  next.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  return true;
}
