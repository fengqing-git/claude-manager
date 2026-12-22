// Bringing the needs-you list into sight from the flow card. The list pins it at its top; where
// the list is hidden or lies over the page, the control that shows it is pressed. Over the page the
// list takes the keyboard itself as it opens.

/** Long enough for the side to switch from a task back to the list. */
const PATIENCE_MS = 600;

/** The first of the needs-you list's entries, once the side shows the list. */
const firstEntry = () => document.querySelector<HTMLElement>('[data-card-entry]');

/** The folded control whose region holds `element`: the list's toggle where it is not in sight. */
function openerOf(element: HTMLElement): HTMLElement | null {
  const controls = document.querySelectorAll<HTMLElement>('[aria-controls][aria-expanded="false"]');
  for (const control of controls) {
    const region = document.getElementById(control.getAttribute('aria-controls') ?? '');
    if (region?.contains(element)) return control;
  }
  return null;
}

/** Call after asking the side to show the list rather than a task. */
export function revealTray(): void {
  const started = Date.now();
  let hasPressed = false;
  const look = () => {
    const entry = firstEntry();
    if (!entry || entry.getClientRects().length === 0) {
      if (entry && !hasPressed) {
        hasPressed = true;
        openerOf(entry)?.click();
      }
      if (Date.now() - started < PATIENCE_MS) requestAnimationFrame(look);
      return;
    }
    const active = document.activeElement;
    if (hasPressed && active !== document.body && active?.contains(entry)) return;
    const isCalm = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    entry.scrollIntoView?.({ block: 'nearest', behavior: isCalm ? 'auto' : 'smooth' });
    entry.querySelector<HTMLElement>('button, textarea')?.focus({ preventScroll: true });
  };
  requestAnimationFrame(look);
}
