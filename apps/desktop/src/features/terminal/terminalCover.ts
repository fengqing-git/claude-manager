// A terminal draws only what can be seen: under the chat its content is skipped
// (TabContent.module.css), and away from the window its element is detached. xterm's own
// IntersectionObserver counts both as off screen and stops drawing, while it keeps reading the
// program's output into its buffer for everything that reads the screen. Coming into view, it
// redraws a frame late, so one whose drawing fell behind stays unseen until then instead of
// flashing the screen it last drew.
import type { IDisposable, Terminal } from '@xterm/xterm';
import { useLayoutEffect } from 'react';
import { type Entry, entries } from './terminalEntries';

/** Marks the terminal's element while it waits for its fresh drawing (TerminalView.module.css). */
export const WAKING = 'data-waking';
/**
 * Frames a terminal coming into view waits for that drawing at most: xterm draws nothing when it
 * has nothing new to show, as after output that only changed the title.
 */
export const WAKE_FRAMES = 3;

/** Terminals with output or a new size that they have not drawn yet. */
const behind = new WeakSet<Terminal>();
const wakings = new WeakMap<Entry, () => void>();

/** Follows whether the terminal's drawing keeps up with its buffer, for as long as it lives. */
export function followDrawing(terminal: Terminal): IDisposable {
  const watches = [
    terminal.onWriteParsed(() => behind.add(terminal)),
    terminal.onResize(() => behind.add(terminal)),
    terminal.onRender(() => behind.delete(terminal)),
  ];
  return {
    dispose: () => {
      for (const watch of watches) watch.dispose();
    },
  };
}

/** The terminal comes into view: one whose drawing fell behind waits unseen for its redraw. */
export function revealTerminal(entry: Entry): void {
  wakings.get(entry)?.();
  if (!behind.has(entry.terminal)) return;
  const { element, terminal } = entry;
  element.setAttribute(WAKING, '');
  let framesLeft = WAKE_FRAMES;
  let frame = 0;
  const stop = () => {
    drawn.dispose();
    cancelAnimationFrame(frame);
    element.removeAttribute(WAKING);
    if (wakings.get(entry) === stop) wakings.delete(entry);
  };
  const countDown = () => {
    framesLeft -= 1;
    if (framesLeft === 0) stop();
    else frame = requestAnimationFrame(countDown);
  };
  const drawn = terminal.onRender(stop);
  frame = requestAnimationFrame(countDown);
  wakings.set(entry, stop);
}

/** Reveals the tab's terminal as the chat stops covering it, before the frame that shows it. */
export function useTerminalCover(tabId: string, isCovered: boolean): void {
  useLayoutEffect(() => {
    if (!isCovered) return;
    return () => {
      const entry = entries.get(tabId);
      if (entry) revealTerminal(entry);
    };
  }, [tabId, isCovered]);
}
