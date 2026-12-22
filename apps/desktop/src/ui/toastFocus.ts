// The keyboard's way to the toasts and back. A dialog gives the focus back to whatever had it as
// the dialog came up; were that a toast's button, gone with its toast, nobody would have it.

const IN_SIGHT = '[role="alertdialog"]:not([data-aside])';

/** What had the focus before it came to the toasts. */
let origin: HTMLElement | null = null;

/** A ref for the toasts' region. */
export function remembersFocus(region: HTMLElement | null): (() => void) | undefined {
  if (!region) return;
  const onFocusIn = ({ relatedTarget }: FocusEvent) => {
    const from = relatedTarget instanceof HTMLElement ? relatedTarget : null;
    if (!region.contains(from)) origin = from;
  };
  // F6 leads here, except from a terminal, whose program may use it itself.
  const onKeyDown = (event: KeyboardEvent) => {
    const { key, altKey, ctrlKey, metaKey, target } = event;
    if (key !== 'F6' || altKey || ctrlKey || metaKey || !(target instanceof Element)) return;
    if (region.contains(target) || target.closest('.xterm') || !region.querySelector(IN_SIGHT)) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    region.focus({ preventScroll: true });
  };
  region.addEventListener('focusin', onFocusIn);
  window.addEventListener('keydown', onKeyDown, { capture: true });
  return () => {
    region.removeEventListener('focusin', onFocusIn);
    window.removeEventListener('keydown', onKeyDown, { capture: true });
  };
}

/** The focus goes back to where it was. */
export function leaveToasts(): void {
  origin?.focus({ preventScroll: true });
}
