// The views whose conversation the daemon's engine runs: a chat tab once its conversation began
// there, and the 協作 page's view of a goal's 駕駛員. Everything a view does goes through the daemon.

const keys = new Set<string>();

export function isDaemonTab(key: string): boolean {
  return keys.has(key);
}

/** The view shows a conversation the daemon runs, from now on until it closes. */
export function noteDaemonTab(key: string): void {
  keys.add(key);
}

export function forgetDaemonTab(key: string): void {
  keys.delete(key);
}
