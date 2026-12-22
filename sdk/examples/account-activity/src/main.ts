// 帳號動態 (Account Activity): a notification when an account starts running, stops or cannot
// start, and a sidebar page that lists the latest changes. An example of the TypeScript SDK.

import { ApiError, accounts, clock, events, log, notify, plugin, stopping, ui, type types } from "@claude-manager/plugin";
import { History, type Entry, type What } from "./history";
import { Text, reasonOf } from "./text";

/** The sidebar page, as the manifest names it. */
const PAGE = "activity";
/** Changes worth a notification; the rest go to the log and the page alone. */
const NOTIFIED: ReadonlySet<What> = new Set(["running", "stopped", "failed"]);

const history = new History();
let text = new Text("en");

export const { lifecycle, uiMessages } = plugin({
  async start(config) {
    text = new Text(config.language);
    await history.load();
    log.info(text.started);
    while (!stopping()) {
      try {
        await follow();
      } catch (error) {
        if (error instanceof ApiError && error.code === "denied") {
          throw error;
        }
        log.warn("lost track of the accounts:", error);
        await clock.sleep(5_000);
      }
    }
  },

  async onMessage(page, message) {
    if ((message as { kind?: unknown } | null)?.kind === "hello") {
      await ui.post(page, { kind: "entries", entries: history.entries });
    }
  },
});

interface Known {
  name: string;
  state: types.AccountState["tag"];
}

/** Follows the accounts until the plugin stops, or the app ends the events, as when the plugin fell behind. */
async function follow(): Promise<void> {
  // Subscribe first, so that no change between reading the accounts and following them is missed.
  const subscription = await events.subscribe(["accounts.status", "accounts.changed", "accounts.removed"]);
  const known = new Map<string, Known>();
  for (const view of await accounts.list()) {
    known.set(view.account.id, { name: view.account.name, state: view.status.state.tag });
  }
  for await (const event of subscription) {
    switch (event.name) {
      case "accounts.status": {
        const { account, status } = event.payload;
        const before = known.get(account);
        const state = status.state;
        // While its disk is moved an account is as it was: what it does next is compared with that.
        if (before === undefined || before.state === state.tag || state.tag === "moving") {
          break;
        }
        before.state = state.tag;
        if (state.tag === "failed") {
          await record({ at: clock.now(), account, name: before.name, what: "failed", ...reasonOf(state.val.error) });
        } else if (state.tag !== "unknown") {
          await record({ at: clock.now(), account, name: before.name, what: state.tag });
        }
        break;
      }
      case "accounts.changed": {
        const { account, status } = event.payload;
        const before = known.get(account.id);
        if (before === undefined) {
          known.set(account.id, { name: account.name, state: status.state.tag });
          await record({ at: clock.now(), account: account.id, name: account.name, what: "added" });
        } else {
          before.name = account.name;
        }
        break;
      }
      case "accounts.removed": {
        const { id } = event.payload;
        const before = known.get(id);
        if (before !== undefined) {
          known.delete(id);
          await record({ at: clock.now(), account: id, name: before.name, what: "removed" });
        }
        break;
      }
    }
  }
}

async function record(entry: Entry): Promise<void> {
  const change = text.change(entry);
  log.info(change);
  await history.add(entry).catch((error: unknown) => log.warn("the history was not saved:", error));
  await ui.post(PAGE, { kind: "entry", entry }).catch((error: unknown) => log.debug("the page did not get it:", error));
  if (NOTIFIED.has(entry.what)) {
    await notify.send(text.name, change).catch((error: unknown) => log.warn("the notification was not sent:", error));
  }
}
