import { log, storage } from "@claude-manager/plugin";

/** What happened to an account. */
export type What = "running" | "stopped" | "failed" | "starting" | "stopping" | "deleting" | "added" | "removed";

/** Why an account could not start, of the reasons the plugin and its page have words for. */
export type Cause = "proxy" | "disk" | "virtualization" | "linux";

/**
 * One change, as the sidebar page shows it. Why an account could not start is kept as a cause
 * rather than as words, so that the page says it in the language it shows.
 */
export interface Entry {
  /** When, in milliseconds since 1970. */
  readonly at: number;
  readonly account: string;
  readonly name: string;
  readonly what: What;
  readonly cause?: Cause;
  /** Why it could not start when there is no cause for it: the app's own words. */
  readonly detail?: string;
}

const KEY = "history";
const KEPT = 50;

/** The latest changes, newest first, kept in the plugin's storage across restarts. */
export class History {
  #entries: Entry[] = [];

  get entries(): readonly Entry[] {
    return this.#entries;
  }

  async load(): Promise<void> {
    const saved = await storage.get(KEY);
    if (saved === undefined) {
      return;
    }
    try {
      const entries: unknown = JSON.parse(saved);
      this.#entries = Array.isArray(entries) ? (entries as Entry[]).slice(0, KEPT) : [];
    } catch {
      log.warn("the saved history is not JSON; starting afresh");
    }
  }

  async add(entry: Entry): Promise<void> {
    this.#entries = [entry, ...this.#entries].slice(0, KEPT);
    await storage.set(KEY, JSON.stringify(this.#entries));
  }
}
