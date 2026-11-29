const pending = new Map<string, Set<Promise<void>>>();

/** Keep manual choices behind every automatic update already sent for this account. */
export function trackProxyRegionUpdate(account: string, request: Promise<unknown>): void {
  const settled = request.then(
    () => {},
    () => {},
  );
  const updates = pending.get(account) ?? new Set<Promise<void>>();
  pending.set(account, updates);
  updates.add(settled);
  void settled.then(() => {
    updates.delete(settled);
    if (updates.size === 0 && pending.get(account) === updates) pending.delete(account);
  });
}

export async function waitForProxyRegionUpdates(account: string): Promise<void> {
  for (;;) {
    const updates = pending.get(account);
    if (!updates?.size) return;
    await Promise.all(updates);
  }
}
