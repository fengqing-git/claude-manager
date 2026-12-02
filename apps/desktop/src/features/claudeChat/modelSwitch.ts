// The model menu's switch: the daemon runs the CLI's own `/model`, which moves the whole session
// (its system prompt, its context window, the terminal's header) from the next message on and, as
// the CLI says, keeps the model as the default for new sessions, so new tabs need no `--model`.
// The menu shows the pick at once and settles on the model the CLI then names.
import { useChatStore } from './chatStore';
import { isModelName } from './launchMode';
import type { ModeSwitchResult } from './sessionModes';
import * as daemon from './viewer/daemonChat';

const FAMILY = /^(opus|sonnet|haiku|fable)$/;

const plain = (model: string) => model.replace(/\[.*$/, '').toLowerCase();

/** Whether the CLI's model is the one asked for: an alias names a family, an id itself. */
export function isModelOf(model: string, asked: string): boolean {
  const wanted = plain(asked);
  const running = plain(model);
  if (running === wanted) return true;
  return FAMILY.test(wanted) && new RegExp(`(^|-)${wanted}(-|$)`).test(running);
}

/** Switches this tab's session to `value` and says only what the CLI confirmed. */
export async function switchModel(tabId: string, value: string): Promise<ModeSwitchResult> {
  const chat = useChatStore.getState().chats[tabId];
  if (chat?.phase !== 'active' || !isModelName(value)) return { status: 'failed', refusal: null };
  return daemon.switchModel(tabId, value);
}
