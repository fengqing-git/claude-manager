import { error as logError } from '@tauri-apps/plugin-log';
import type { Connection } from '../client';
import { createTauriDaemon } from './daemon';
import { createTauriHost } from './host';

/** Longest error text written to gui.log; stacks beyond this add nothing useful. */
const MAX_REPORT = 4000;

function describe(reason: unknown): string {
  if (reason instanceof Error) return reason.stack ?? `${reason.name}: ${reason.message}`;
  return String(reason);
}

/** Uncaught errors go to gui.log next to the daemon's logs, where a bug report starts. */
function reportUncaughtErrors(): void {
  const report = (kind: string, reason: unknown) => {
    void logError(`${kind}: ${describe(reason)}`.slice(0, MAX_REPORT)).catch(() => {});
  };
  window.addEventListener('error', (event) =>
    report('uncaught error', event.error ?? event.message),
  );
  window.addEventListener('unhandledrejection', (event) =>
    report('unhandled rejection', event.reason),
  );
}

/** The interface's link to the desktop shell and, through it, the background service. */
export function createTauriConnection(): Connection {
  reportUncaughtErrors();
  return { client: createTauriDaemon(), host: createTauriHost() };
}
