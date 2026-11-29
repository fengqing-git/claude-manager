/**
 * How an organization's managed settings treat the chat plugin. `none`: the account has no
 * organization. `userTier`: its administrator has not enabled the plugin, so Claude Code's security
 * plugin sends questions, plans and permission requests past it, to the terminal. `seated`: the
 * organization runs the plugin ahead of the security plugin, which still has the last word.
 */
export type MockOrganizationMode = 'none' | 'userTier' | 'seated';

/** What became of the plugin's copy in the directory the organization reads it from. */
export type MockMarketplace = 'installed' | 'current' | 'repaired';

/** The organization switches of the mock, shared by the scripted bridge of every chat tab. */
export class MockOrganization {
  /** A chat tab keeps the mode it was opened under. */
  mode: MockOrganizationMode = 'none';
  private isRepairDue = false;
  private readonly installedFor = new Set<string>();
  private readonly waiting = new Set<() => void>();

  /** The next bridge to start finds the directory changed since it was last installed. */
  repairNext(): void {
    this.isRepairDue = true;
  }

  /** Installs the directory for `account`, as each starting bridge does, and says how it went. */
  installMarketplace(account: string): MockMarketplace {
    const isFirst = !this.installedFor.has(account);
    this.installedFor.add(account);
    if (this.isRepairDue) {
      this.isRepairDue = false;
      return 'repaired';
    }
    // An organization seats the plugin from a directory that is already there.
    return isFirst && this.mode !== 'seated' ? 'installed' : 'current';
  }

  /** Keeps `answer` for a prompt that waits in a tab's terminal; the returned function drops it. */
  waitInTerminal(answer: () => void): () => void {
    this.waiting.add(answer);
    return () => this.waiting.delete(answer);
  }

  /** The person answers, in the terminal, every prompt that waits there. */
  answerInTerminal(): void {
    for (const answer of [...this.waiting]) answer();
  }
}
