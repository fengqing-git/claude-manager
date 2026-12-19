// Errors React catches while it renders: an error boundary that takes one in leaves no trace of
// it otherwise. Every window says each in the console; the main window also writes it to gui.log
// with the components it came from and its route, once in a while for one that a loop throws
// again and again. The other windows may not write the log.
import { error as logError } from '@tauri-apps/plugin-log';
import type { RootOptions } from 'react-dom/client';
import { detectHost } from './platform';

/** Longest entry, as for the window's uncaught errors (`ipc/tauri/index.ts`). */
const MAX_ENTRY = 4000;
/** What an entry keeps of the error and its stack, however long the components after it run. */
const MIN_DETAIL = 1500;
/** The same error is written once in this long. */
const REPEAT_MS = 10_000;

const writtenAt = new Map<string, number>();
const componentStacks = new WeakMap<object, string>();

/** What an error says, then its stack: WebKit's stack leaves the message out. */
export function errorDetail(error: unknown): string {
  if (!(error instanceof Error)) return String(error);
  const head = error.message ? `${error.name}: ${error.message}` : error.name;
  const stack = error.stack ?? '';
  return stack.startsWith(head) ? stack : `${head}\n${stack}`.trimEnd();
}

/** The components a caught error came from, once React has said; null until then. */
export function componentStackOf(error: unknown): string | null {
  if (typeof error !== 'object' || error === null) return null;
  return componentStacks.get(error) ?? null;
}

/** The window's route; never the query, which may name folders. */
export function currentRoute(): string {
  return window.location.hash.replace(/^#/, '').split('?')[0] || window.location.pathname;
}

/** Whether `text` was written less than `REPEAT_MS` ago; forgets what is older. */
function isRepeat(text: string, now: number): boolean {
  for (const [written, at] of writtenAt) if (now - at >= REPEAT_MS) writtenAt.delete(written);
  if (writtenAt.has(text)) return true;
  writtenAt.set(text, now);
  return false;
}

/**
 * At most `MAX_ENTRY` long. A stack that would fill it is cut to make room for the components,
 * which say where in the app it happened: a render loop's runs to a hundred frames on a Mac.
 */
function logEntry(kind: 'caught' | 'uncaught', text: string, components: string | null): string {
  const head = `render error (${kind}) at ${currentRoute()}: `;
  const tail = `\ncomponents:\n${components ?? 'unknown'}`;
  const room = Math.max(MIN_DETAIL, MAX_ENTRY - head.length - tail.length);
  const detail = text.length > room ? `${text.slice(0, room - 1)}…` : text;
  return `${head}${detail}${tail}`.slice(0, MAX_ENTRY);
}

function writeLog(kind: 'caught' | 'uncaught', error: unknown, components: string | null): void {
  const text = errorDetail(error);
  if (detectHost() !== 'tauri' || isRepeat(text, Date.now())) return;
  void logError(logEntry(kind, text, components)).catch(() => {});
}

/** For a window's `createRoot`: React hands these the errors it catches, by a boundary or none. */
export function renderErrorOptions({
  toGuiLog,
}: {
  /** Only the main window may write gui.log. */
  toGuiLog: boolean;
}): Pick<RootOptions, 'onCaughtError' | 'onUncaughtError'> {
  const report =
    (kind: 'caught' | 'uncaught') => (error: unknown, info: { componentStack?: string }) => {
      console.error(error);
      const components = info.componentStack?.replace(/^\n/, '') || null;
      if (components && typeof error === 'object' && error !== null) {
        componentStacks.set(error, components);
      }
      if (toGuiLog) writeLog(kind, error, components);
    };
  return { onCaughtError: report('caught'), onUncaughtError: report('uncaught') };
}
