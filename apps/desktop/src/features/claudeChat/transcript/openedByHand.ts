// Whether what the person pressed in the conversation opened something there: following its end
// would then carry off the very line they pressed.

/** A button of the conversation as it stood before the press did anything. */
export interface Press {
  control: Element;
  isOpen: boolean;
  /** How tall the conversation was, and what it drew. */
  height: number;
  rows: unknown;
}

const isOpen = (control: Element) => control.getAttribute('aria-expanded') === 'true';

export function pressOf(target: EventTarget | null, height: number, rows: unknown): Press | null {
  const control = target instanceof Element ? target.closest('button, summary') : null;
  return control && { control, isOpen: isOpen(control), height, rows };
}

/**
 * The conversation grew since the press, and by it: its button now stands open over something in
 * `log`, or a fold went away for what it held. Text streaming in under any other press is not it.
 */
export function hasOpened(press: Press, log: Element, height: number, rows: unknown): boolean {
  const { control } = press;
  if (height <= press.height) return false;
  if (!control.isConnected) return rows === press.rows;
  if (press.isOpen || !isOpen(control)) return false;
  const panel = control.getAttribute('aria-controls');
  return panel === null || log.contains(document.getElementById(panel));
}
