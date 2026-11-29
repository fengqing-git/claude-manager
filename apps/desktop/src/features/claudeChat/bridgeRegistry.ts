// The bridge each chat tab talks through right now, and where each chat tab was opened.
import type { BridgeStream } from './bridgeStream';
import type { BridgeCommand } from './protocol';
import type { BridgePort } from './worktree/worktreeRequests';

export interface Bridge {
  stream: BridgeStream;
  /** Arguments for the tab's `claude`: empty means a plain terminal. */
  args: Promise<string[]>;
  /** Where questions about the repository go out; it outlives the tab while a removal runs. */
  port: BridgePort;
}

export const bridges = new Map<string, Bridge>();
/** The account and folder each chat tab was opened in; kept until the tab closes. */
export const folders = new Map<string, { instance: string; cwd: string }>();

export function send(tabId: string, command: BridgeCommand): void {
  bridges.get(tabId)?.stream.write(`${JSON.stringify(command)}\n`);
}

export function hasBridge(tabId: string): boolean {
  return bridges.has(tabId);
}

/** The account and folder a chat tab was opened in; null for a tab that has no chat. */
export function tabFolder(tabId: string): { instance: string; cwd: string } | null {
  return folders.get(tabId) ?? null;
}
