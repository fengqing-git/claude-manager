// Fast mode and the output style: the daemon runs the CLI's `/fast` and `/output-style`, which the
// CLI queues until the session is idle. A switch counts only once the CLI's own word confirms it,
// as for Ultracode.
import { useChatStore } from './chatStore';
import type { ModelChoice } from './modelCatalog';
import * as daemon from './viewer/daemonChat';

export { NO_MODES, type SessionModes } from './chatModel';

export type ModeSwitchResult =
  /** What the switch costs, the next request reading the whole conversation again, the daemon
   * says in the conversation itself. */
  | { status: 'done' }
  /** Another switch of the same kind is under way in this tab; this one did nothing. */
  | { status: 'busy' }
  /** The CLI has not answered; the command may still run once the session is idle. */
  | { status: 'unconfirmed' }
  /** `refusal`: the CLI's first sentence, when it gave one. */
  | { status: 'failed'; refusal: string | null };

/** Where Claude Code has not said which models have fast mode. */
const FAST_FAMILY = /opus|fable/i;

/** Whether fast mode runs on a model: as Claude Code says of it, else by its family. */
export function supportsFast(model: Pick<ModelChoice, 'value' | 'name' | 'hasFast'>): boolean {
  return model.hasFast ?? (FAST_FAMILY.test(model.value) || FAST_FAMILY.test(model.name));
}

/** The CLI's default style: none named, or `default` in any case. */
export function isDefaultStyle(name: string | null): boolean {
  return name === null || name.trim().toLowerCase() === 'default';
}

const isActive = (tabId: string) => useChatStore.getState().chats[tabId]?.phase === 'active';

/** Turns fast mode on or off for this tab's session and says only what the CLI confirmed. */
export function switchFast(tabId: string, isOn: boolean): Promise<ModeSwitchResult> {
  if (!isActive(tabId)) return Promise.resolve({ status: 'failed', refusal: null });
  return daemon.switchFast(tabId, isOn);
}

/** Switches the folder's output style, from the next message on, as the CLI confirms it. */
export function switchOutputStyle(tabId: string, name: string): Promise<ModeSwitchResult> {
  if (!isActive(tabId)) return Promise.resolve({ status: 'failed', refusal: null });
  return daemon.switchOutputStyle(tabId, name);
}
