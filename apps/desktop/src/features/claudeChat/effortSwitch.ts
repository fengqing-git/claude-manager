// The effort menu's switch: the daemon runs the CLI's own `/effort`, which sets the session's
// effort from the next message on. The CLI keeps low to xhigh as that model's default for new
// sessions and max for this session alone; this app starts its own tabs at the folder's effort
// either way. The menu shows the pick at once and settles on the level the CLI says it set.
import { rememberChoice } from './chatActions';
import { useChatStore } from './chatStore';
import { isEffort } from './modelCatalog';
import type { ModeSwitchResult } from './sessionModes';
import * as daemon from './viewer/daemonChat';

/** Switches this tab's session to `level` and says only what the CLI confirmed. */
export async function switchEffort(tabId: string, level: string): Promise<ModeSwitchResult> {
  const chat = useChatStore.getState().chats[tabId];
  if (chat?.phase !== 'active' || !isEffort(level)) return { status: 'failed', refusal: null };
  const result = await daemon.switchEffort(tabId, level);
  if (result.status === 'done') rememberChoice(tabId, { effort: level });
  return result;
}
