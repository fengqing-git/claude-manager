// One tab stop for the comment buttons of a change, walked with the arrows, as in a grid.
import { type FocusEvent, type KeyboardEvent, type RefObject, useLayoutEffect } from 'react';

const SELECTOR = 'button[data-line]';

function buttonsOf(box: HTMLElement | null): HTMLButtonElement[] {
  return [...(box?.querySelectorAll<HTMLButtonElement>(SELECTOR) ?? [])];
}

function makeStop(buttons: readonly HTMLButtonElement[], stop: HTMLButtonElement): void {
  for (const button of buttons) button.tabIndex = button === stop ? 0 : -1;
}

const MOVES: Readonly<Record<string, (at: number, count: number) => number>> = {
  ArrowUp: (at) => at - 1,
  ArrowDown: (at) => at + 1,
  Home: () => 0,
  End: (_, count) => count - 1,
};

export function useLineRoving(box: RefObject<HTMLElement | null>) {
  // The buttons are drawn out of the tab order; after each drawing one of them is in it.
  useLayoutEffect(() => {
    const buttons = buttonsOf(box.current);
    const [first] = buttons;
    if (first && !buttons.some((button) => button.tabIndex === 0)) first.tabIndex = 0;
  });
  return {
    onKeyDown(event: KeyboardEvent<HTMLElement>) {
      const move = MOVES[event.key];
      const target = event.target as HTMLElement;
      if (!move || !target.matches(SELECTOR)) return;
      event.preventDefault();
      const buttons = buttonsOf(box.current);
      const at = buttons.indexOf(target as HTMLButtonElement);
      const next = buttons[Math.max(0, Math.min(buttons.length - 1, move(at, buttons.length)))];
      if (!next) return;
      makeStop(buttons, next);
      next.focus();
    },
    onFocus(event: FocusEvent<HTMLElement>) {
      const target = event.target as HTMLElement;
      if (target.matches(SELECTOR)) makeStop(buttonsOf(box.current), target as HTMLButtonElement);
    },
  };
}
