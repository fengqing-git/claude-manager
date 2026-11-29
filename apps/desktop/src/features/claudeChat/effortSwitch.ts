// The effort menu's switch: the plugin runs the CLI's own `/effort`, which sets the session's effort
// from the next message on. The CLI keeps low to xhigh as that model's default for new sessions and
// max for this session alone; this app starts its own tabs at the folder's effort either way. The
// menu shows the pick at once and settles on the level the CLI says it set.
import { rememberChoice, requestAnswer } from './bridgeSession';
import { useChatStore } from './chatStore';
import { isEffort } from './modelCatalog';
import type { ModeSwitchResult } from './sessionModes';
import { confirmEffortChange } from './terminalConfirm';
import * as daemon from './viewer/daemonChat';
import { isDaemonTab } from './viewer/engineSwitch';

/** `/effort` waits until the session is idle; the menu offers it only then. */
const ANSWER_WAIT_MS = 30_000;
const MAX_REASON_CHARS = 300;

/** Switches this tab's session to `level` and says only what the CLI confirmed. */
export async function switchEffort(tabId: string, level: string): Promise<ModeSwitchResult> {
  const store = useChatStore.getState();
  const chat = store.chats[tabId];
  if (chat?.phase !== 'active' || !isEffort(level)) return { status: 'failed', refusal: null };
  if (isDaemonTab(tabId)) {
    const result = await daemon.switchEffort(tabId, level);
    if (result.status === 'done') rememberChoice(tabId, { effort: level });
    return result;
  }
  if (chat.switchingEffort !== null) return { status: 'busy' };
  store.setSwitchingEffort(tabId, level);
  const answering = requestAnswer(tabId, { type: 'switch_effort', level }, ANSWER_WAIT_MS);
  // While the prompt cache is warm, the CLI asks in the terminal first. Watched from once the
  // request is out, the view answers that dialog, or shows the terminal for one it does not know.
  const confirming = confirmEffortChange(tabId, level);
  try {
    const answer = await answering;
    if (!answer) return { status: 'unconfirmed' };
    const reason = answer.text.trim().slice(0, MAX_REASON_CHARS);
    // Neither a level nor words: the CLI may yet have set it, and the next request will say.
    if (answer.level === null && reason === '') return { status: 'unconfirmed' };
    if (answer.level !== level) return { status: 'failed', refusal: reason === '' ? null : reason };
    rememberChoice(tabId, { effort: level });
    return confirming.stop() === 'confirm'
      ? { status: 'done', isReread: true }
      : { status: 'done' };
  } finally {
    confirming.stop();
    useChatStore.getState().setSwitchingEffort(tabId, null);
  }
}
