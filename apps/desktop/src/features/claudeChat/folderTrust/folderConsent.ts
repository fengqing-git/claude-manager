// The person's yes to an agent working in a folder it was never used in: given in a tab, and sent
// along with that tab's next start (`trustsFolder`). The daemon keeps it from then on, for the
// whole account, so nothing of it is kept here once the conversation started.
import type { TerminalTab } from '@/features/terminal/terminalStore';

const allowed = new Set<string>();

/** Whether the tab did not start because nobody said yet that its agent may work in its folder. */
export function asksAboutFolder({ phase, error }: Pick<TerminalTab, 'phase' | 'error'>): boolean {
  return phase === 'failed' && error?.code === 'provider_folder_not_trusted';
}

export function allowFolder(tabId: string): void {
  allowed.add(tabId);
}

/** What the tab's next start says of its folder. */
export function folderConsent(tabId: string): { trustsFolder?: true } {
  return allowed.has(tabId) ? { trustsFolder: true } : {};
}

export function forgetConsent(tabId: string): void {
  allowed.delete(tabId);
}
