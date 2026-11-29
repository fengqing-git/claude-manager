// The CLI asks in its terminal before a switch that makes the next request read the whole
// conversation again ("Change effort level? … ❯ 1. Yes, switch to low / 2. No, go back … Enter to
// confirm · Esc to cancel"). The chat view cannot show that dialog, so while one of its own switches
// waits on the CLI, it watches the terminal behind it. It acts only on a dialog that opened after
// the switch was sent and that is what the terminal ends with: it answers the one it knows to be
// that very switch, and shows the terminal for any other, never typing into it.
import { inputTerminal, readTerminalTail } from '@/features/terminal/terminalRegistry';
import { showChatPane } from './bridgeSession';

const TAIL_ROWS = 30;
const POLL_MS = 100;
/** The longest dialog read, from the rule above it down to its footer. */
const MAX_DIALOG_ROWS = 16;
/** Every such dialog ends with this while it is open; the terminal may have wrapped it once. */
const FOOTER = /^Enter to confirm\s*·\s*Esc to cancel$/;
/** The line Claude Code draws above its prompt box and its dialogs. */
const RULE = /─{8,}/;
const OPTION = /^(?:❯\s*)?(\d+)\.\s+(.+)$/;
const EFFORT_TITLE = 'Change effort level?';
const MODEL_TITLE = 'Switch model?';

/** What the view does with a dialog: answer it with option 1, show the terminal, or leave it. */
export type DialogAction = 'confirm' | 'show' | null;

export interface TerminalWatch {
  /** Stops watching, and says what it did with a dialog, if anything. */
  stop(): DialogAction;
}

/**
 * The dialog the terminal ends with, as its rows from the first under the rule above it down to
 * the footer, blank ones left out; null when the last rows are no dialog's footer.
 */
export function dialogAtBottom(screen: string): readonly string[] | null {
  const rows = screen.split('\n').map((row) => row.trim());
  while (rows.length > 0 && rows.at(-1) === '') rows.pop();
  const last = rows.length - 1;
  const footerRows = FOOTER.test(rows[last] ?? '')
    ? 1
    : FOOTER.test(`${rows[last - 1] ?? ''} ${rows[last] ?? ''}`)
      ? 2
      : 0;
  if (footerRows === 0) return null;
  let start = last - footerRows + 1;
  while (start > 0 && last - start < MAX_DIALOG_ROWS && !RULE.test(rows[start - 1] ?? '')) {
    start -= 1;
  }
  if (start > 0 && !RULE.test(rows[start - 1] ?? '')) return null;
  return rows.slice(start, last - footerRows + 1).filter((row) => row !== '');
}

function optionsOf(dialog: readonly string[]): { number: string; text: string }[] {
  return dialog.flatMap((row) => {
    const match = OPTION.exec(row);
    return match?.[1] && match[2] ? [{ number: match[1], text: match[2].trim() }] : [];
  });
}

/**
 * What to do with `dialog` while the view switches the effort to `level`: answer the CLI's own
 * confirmation of exactly that switch; show the terminal for one worded otherwise; leave any other
 * dialog alone, a permission request above all.
 */
export function effortDecision(dialog: readonly string[], level: string): DialogAction {
  if (dialog[0] !== EFFORT_TITLE) return null;
  const options = optionsOf(dialog);
  const isKnown =
    options.length === 2 &&
    options[0]?.number === '1' &&
    options[0].text === `Yes, switch to ${level}` &&
    options[1]?.number === '2' &&
    options[1].text.startsWith('No');
  return isKnown ? 'confirm' : 'show';
}

/** Whatever the CLI asks while the view switches a mode: the person answers it, in the terminal. */
export function showAnyDialog(): DialogAction {
  return 'show';
}

/** A model switch's confirmation shows only when a hook asked for one: the person answers it. */
export function modelDecision(dialog: readonly string[]): DialogAction {
  return dialog[0] === MODEL_TITLE ? 'show' : null;
}

/**
 * Watches the terminal for a dialog that opens after now, and acts on it once as `decide` says.
 * A dialog already open as it starts is someone else's: it waits for that one to close first.
 */
export function watchDialogs(
  tabId: string,
  decide: (dialog: readonly string[]) => DialogAction,
): TerminalWatch {
  const dialogNow = () => dialogAtBottom(readTerminalTail(tabId, TAIL_ROWS));
  let isArmed = dialogNow() === null;
  let done: DialogAction = null;
  const look = () => {
    if (done) return;
    const dialog = dialogNow();
    if (!isArmed) {
      isArmed = dialog === null;
      return;
    }
    if (!dialog) return;
    const action = decide(dialog);
    if (action === 'confirm') inputTerminal(tabId, '1');
    else if (action === 'show') showChatPane(tabId, 'terminal');
    done = action;
  };
  const timer = window.setInterval(look, POLL_MS);
  return {
    stop: () => {
      window.clearInterval(timer);
      return done;
    },
  };
}

/** The CLI's confirmation of the view's change of effort to `level`, answered for the person. */
export function confirmEffortChange(tabId: string, level: string): TerminalWatch {
  return watchDialogs(tabId, (dialog) => effortDecision(dialog, level));
}
