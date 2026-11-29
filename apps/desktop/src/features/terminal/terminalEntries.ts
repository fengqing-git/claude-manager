import type { FitAddon } from '@xterm/addon-fit';
import type { SearchAddon } from '@xterm/addon-search';
import type { Terminal } from '@xterm/xterm';
import type { TerminalSession } from '@/ipc/client';
import type { FlowControl } from './flowControl';
import type { CellWatcher } from './seeThroughCells';
import type { SessionTarget } from './terminalRegistry';

/** A held session's output as this terminal has it: its host, and how many bytes came. */
export interface HeldLink {
  host: string;
  position: number;
}

export interface Entry {
  terminal: Terminal;
  fit: FitAddon;
  search: SearchAddon;
  element: HTMLDivElement;
  opened: boolean;
  session: TerminalSession | null;
  /** Feeds the current session's output to the terminal. */
  flow: FlowControl | null;
  target: SessionTarget | null;
  /** A session waiting for the terminal's first real size. */
  pendingConnect: (() => void) | null;
  disposeInput: () => void;
  cancelImagePaste: () => void;
  /** Lifts programs' cell backgrounds into tints while a wallpaper shows through. */
  cells: CellWatcher | null;
  /**
   * Kept output is being replayed: what the terminal answers and the sizes it takes on stay
   * away from the program, which had its answers and its sizes long ago.
   */
  isReplaying: boolean;
  /** The background service holds this session for a chat tab's host. */
  held: HeldLink | null;
}

/** Every tab's terminal, kept outside React so sessions outlive the views that show them. */
export const entries = new Map<string, Entry>();
