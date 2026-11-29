// The model menu's switch: the plugin runs the CLI's own `/model`, which moves the whole session
// (its system prompt, its context window, the terminal's header) from the next message on and, as
// the CLI says, keeps the model as the default for new sessions, so new tabs need no `--model`.
// The menu shows the pick at once and settles on the model the CLI then names.
import { requestAnswer } from './bridgeSession';
import { useChatStore } from './chatStore';
import { isModelName } from './launchMode';
import type { ModeSwitchResult } from './sessionModes';
import { modelDecision, watchDialogs } from './terminalConfirm';
import * as daemon from './viewer/daemonChat';
import { isDaemonTab } from './viewer/engineSwitch';

/** `/model` waits until the session is idle; the menu offers it only then. */
const ANSWER_WAIT_MS = 30_000;
const MAX_REASON_CHARS = 300;
const FAMILY = /^(opus|sonnet|haiku|fable)$/;

const plain = (model: string) => model.replace(/\[.*$/, '').toLowerCase();

/** Whether the CLI's model is the one asked for: an alias names a family, an id itself. */
export function isModelOf(model: string, asked: string): boolean {
  const wanted = plain(asked);
  const running = plain(model);
  if (running === wanted) return true;
  return FAMILY.test(wanted) && new RegExp(`(^|-)${wanted}(-|$)`).test(running);
}

/** The CLI's own reason, without the tags or the request id that mean nothing to the person. */
function reasonOf(text: string): string | null {
  const reason = text
    .replace(/\s*\(request id:[^)]*\)/gi, '')
    .trim()
    .slice(0, MAX_REASON_CHARS);
  return reason === '' ? null : reason;
}

/** Switches this tab's session to `value` and says only what the CLI confirmed. */
export async function switchModel(tabId: string, value: string): Promise<ModeSwitchResult> {
  const store = useChatStore.getState();
  const chat = store.chats[tabId];
  if (chat?.phase !== 'active' || !isModelName(value)) return { status: 'failed', refusal: null };
  if (isDaemonTab(tabId)) return daemon.switchModel(tabId, value);
  if (chat.switchingModel !== null) return { status: 'busy' };
  store.setSwitchingModel(tabId, value);
  const answering = requestAnswer(tabId, { type: 'switch_model', model: value }, ANSWER_WAIT_MS);
  // The plugin lets the view's switch through without the CLI's confirmation. A hook that asks
  // for one still gets it, in the terminal, where the person can answer.
  const asked = watchDialogs(tabId, modelDecision);
  try {
    const answer = await answering;
    if (!answer) return { status: 'unconfirmed' };
    if (answer.model === null || !isModelOf(answer.model, value)) {
      return { status: 'failed', refusal: reasonOf(answer.text) };
    }
    // A tab started from this one starts on the pick as it was spelled here.
    useChatStore.getState().setPickedModel(tabId, value);
    return answer.isCacheWarm ? { status: 'done', isReread: true } : { status: 'done' };
  } finally {
    asked.stop();
    useChatStore.getState().setSwitchingModel(tabId, null);
  }
}
