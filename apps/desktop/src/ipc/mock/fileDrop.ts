// Files dragged onto the browser window, handed over the way the desktop shell reports a drop,
// and the drops the developer page plays. A browser gives the files themselves and no path.
import type { DropPosition, DroppedFile, FileDropEvent, Unsubscribe } from '../client';

/** The shell hands over this many of a drop's items, as the desktop app's does. */
const MAX_FILES = 64;
/** A played drop hovers this long before it lands, so the drop target shows. */
export const HOVER_MS = 500;

export interface MockFileDrop {
  onFileDrop(listener: (event: FileDropEvent) => void): Unsubscribe;
  /**
   * Plays a drop of `files`. With nothing listening yet (the developer page is in front, so no
   * message box is), it waits for the next listener: the box of the tab one goes back to.
   */
  simulateFileDrop(files: readonly DroppedFile[]): void;
}

function hasFiles(event: DragEvent): boolean {
  return Array.from(event.dataTransfer?.types ?? []).includes('Files');
}

function positionOf(event: DragEvent): DropPosition | undefined {
  const { clientX: x, clientY: y } = event;
  return typeof x === 'number' && typeof y === 'number' ? { x, y } : undefined;
}

export function createMockFileDrop(
  target: Window | null = typeof window === 'undefined' ? null : window,
): MockFileDrop {
  const listeners = new Set<(event: FileDropEvent) => void>();
  let waiting: readonly DroppedFile[] | null = null;
  /** Enter and leave come for every element the pointer crosses; the window is entered once. */
  let depth = 0;
  /** A browser repeats `dragover` while the pointer rests; the shell reports moves only. */
  let last: DropPosition | null = null;

  const emit = (event: FileDropEvent) => {
    for (const listener of [...listeners]) listener(event);
  };
  const play = (files: readonly DroppedFile[]) => {
    emit({ phase: 'enter' });
    setTimeout(() => emit({ phase: 'drop', files: files.slice(0, MAX_FILES) }), HOVER_MS);
  };

  if (target) {
    target.addEventListener('dragenter', (event) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      depth += 1;
      if (depth === 1) {
        const position = positionOf(event);
        last = position ?? null;
        emit({ phase: 'enter', position });
      }
    });
    // Without this the browser opens a dropped file in place of the app.
    target.addEventListener('dragover', (event) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      const position = positionOf(event);
      if (!position || (last && last.x === position.x && last.y === position.y)) return;
      last = position;
      emit({ phase: 'over', position });
    });
    target.addEventListener('dragleave', (event) => {
      if (!hasFiles(event) || depth === 0) return;
      depth -= 1;
      if (depth === 0) {
        last = null;
        emit({ phase: 'leave' });
      }
    });
    target.addEventListener('drop', (event) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      depth = 0;
      last = null;
      const files = Array.from(event.dataTransfer?.files ?? [])
        .slice(0, MAX_FILES)
        .map((file): DroppedFile => ({ path: null, file, name: file.name }));
      emit({ phase: 'drop', files, position: positionOf(event) });
    });
  }

  return {
    onFileDrop(listener) {
      listeners.add(listener);
      if (waiting) {
        const files = waiting;
        waiting = null;
        // Every box of the page has subscribed by then; the one on screen takes it.
        setTimeout(() => play(files), HOVER_MS);
      }
      return () => void listeners.delete(listener);
    },
    simulateFileDrop(files) {
      if (listeners.size > 0) play(files);
      else waiting = files;
    },
  };
}
