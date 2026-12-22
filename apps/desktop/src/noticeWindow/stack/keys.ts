import type { KeyboardEvent } from 'react';
import { isComposing } from '@/features/claudeChat/kit/isComposing';

// Moving about with the keyboard, once a field has brought it here: arrows go from one thing to
// press to the next as they are seen, digits pick an answer, and Escape takes one step back.

const isField = (element: EventTarget): element is HTMLTextAreaElement =>
  element instanceof HTMLTextAreaElement;

/** Everything arrows stop at, from the top of the pile down. */
function stopsOf(stack: HTMLElement): HTMLElement[] {
  const cards = [...stack.querySelectorAll<HTMLElement>('[data-card]:not([data-leaving])')];
  const placeOf = (card: HTMLElement) => Number(card.dataset.card);
  cards.sort((a, b) => placeOf(b) - placeOf(a));
  return cards.flatMap((card) => [
    ...card.querySelectorAll<HTMLElement>('[data-stop]:not(:disabled)'),
  ]);
}

/** Whether an arrow leaves the field, rather than moving within what is typed. */
function leavesField(field: HTMLTextAreaElement, isUp: boolean): boolean {
  const { selectionStart, selectionEnd, value } = field;
  if (selectionStart !== selectionEnd) return false;
  return isUp ? selectionStart === 0 : selectionEnd === value.length;
}

function onArrow(event: KeyboardEvent<HTMLElement>): void {
  const isUp = event.key === 'ArrowUp';
  const { target } = event;
  if (isField(target) && !leavesField(target, isUp)) return;
  const stops = stopsOf(event.currentTarget);
  const at = stops.findIndex((stop) => stop.contains(target as Node));
  const next = at < 0 ? stops.at(isUp ? -1 : 0) : stops[at + (isUp ? -1 : 1)];
  if (!next) return;
  event.preventDefault();
  next.focus();
}

function onDigit(event: KeyboardEvent<HTMLElement>): void {
  if (isField(event.target)) return;
  const option = event.currentTarget.querySelector<HTMLElement>(
    `[data-card]:not([data-leaving]) > [data-open] [data-option="${event.key}"]:not(:disabled)`,
  );
  if (!option) return;
  event.preventDefault();
  option.focus();
  // A click like any other, so the card's guard has its say.
  option.click();
}

export function onStackKey(event: KeyboardEvent<HTMLElement>, onEscape: () => void): void {
  if (isComposing(event) || event.metaKey || event.ctrlKey || event.altKey) return;
  if (event.key === 'Escape') {
    event.preventDefault();
    onEscape();
  } else if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
    onArrow(event);
  } else if (/^[1-9]$/.test(event.key) && !event.repeat) {
    onDigit(event);
  }
}
