// Which engine runs each chat tab's conversation (`docs/daemon-chat/stage2.md`, 遷移與回退): the
// daemon's, when `chat.hello` turns it on as the tab starts, else the app's own (stage 1). A tab
// keeps the engine it started on, across reloads and relaunches: the host says which. Nothing
// here changes what an app-engine tab does.
import type { ChatCalls, ChatEngineRefusal } from '@/ipc/chat';
import { engineRefusalOf, isChatUnsupported } from '@/ipc/chat';
import { toApiError } from '@/ipc/errors';
import type { Capability, ChatEngineReason, ChatHelloAnswer } from '@/ipc/types';

export type TabEngine = 'app' | 'daemon';

/** The contract this app speaks (`cm-chat-proto`'s `CHAT_PROTOCOL`). */
export const CONTRACT_PROTOCOL = 1;

/** The daemon takes a question card skipped whole (`answer.question.isSkipped`). */
export const SKIP_QUESTIONS: Capability = 'skipQuestions';

/** What a desktop tab can do beyond the base contract. */
export const DESKTOP_CAPABILITIES: readonly Capability[] = [
  'images',
  'queue',
  'planModes',
  'fullAccess',
  'itemText',
  'history',
  'slashCommands',
  'tasks',
  'subSessions',
  'terminal',
  'desktopControls',
  SKIP_QUESTIONS,
];

/** What the daemon needs to have for a tab to run on its engine. */
const NEEDED: readonly Capability[] = ['terminal', 'desktopControls', 'images', 'queue'];

export interface EngineSwitch {
  isOn: boolean;
  /** What decided it; null when the daemon did not say, or has no chat service. */
  reason: ChatEngineReason | null;
  /** What the daemon can do beyond the base contract. */
  capabilities: readonly string[];
}

export const ENGINE_OFF: EngineSwitch = { isOn: false, reason: null, capabilities: [] };

const engines = new Map<string, TabEngine>();
const listeners = new Set<(tabId: string, engine: TabEngine) => void>();

export function engineOf(tabId: string): TabEngine {
  return engines.get(tabId) ?? 'app';
}

export function isDaemonTab(tabId: string): boolean {
  return engines.get(tabId) === 'daemon';
}

/** The tab runs on `engine` from now on; set once, as it starts or is put back. */
export function noteEngine(tabId: string, engine: TabEngine): void {
  if (engines.get(tabId) === engine) return;
  if (engine === 'app') engines.delete(tabId);
  else engines.set(tabId, engine);
  for (const listener of listeners) listener(tabId, engine);
}

export function forgetEngine(tabId: string): void {
  engines.delete(tabId);
}

export function onEngineChange(listener: (tabId: string, engine: TabEngine) => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Whether the daemon's answer to `chat.hello` lets a tab start on its engine. */
export function engineSwitchOf(answer: ChatHelloAnswer): EngineSwitch {
  const reason = answer.engine?.reason ?? null;
  const speaks =
    answer.minProtocol <= CONTRACT_PROTOCOL &&
    CONTRACT_PROTOCOL <= answer.protocol &&
    NEEDED.every((capability) => answer.capabilities.includes(capability));
  return {
    isOn: answer.engine?.isOn === true && speaks,
    reason,
    capabilities: answer.capabilities,
  };
}

/**
 * Asks the daemon whether a tab that starts now runs on its engine. A daemon without the chat
 * service (`unsupported`), or any other failure, means no: the tab starts as in stage 1.
 */
export async function readEngineSwitch(calls: Pick<ChatCalls, 'hello'>): Promise<EngineSwitch> {
  try {
    const answer = await calls.hello({
      protocol: CONTRACT_PROTOCOL,
      capabilities: [...DESKTOP_CAPABILITIES],
    });
    return engineSwitchOf(answer);
  } catch {
    return ENGINE_OFF;
  }
}

/**
 * Whether a refused `chat.start` leaves the tab to the app's engine. `unsupported`, the engine
 * turned off or paused since `chat.hello` (`engineOff`, `enginePaused`) and internal errors do
 * (`stage2.md`); so does every other refusal, so that a tab always opens.
 */
export function startsOnAppInstead(
  error: unknown,
): 'unsupported' | ChatEngineRefusal | 'internal' | 'other' {
  const refusal = engineRefusalOf(error);
  if (refusal) return refusal;
  if (isChatUnsupported(error)) return 'unsupported';
  return toApiError(error).code === 'internal' ? 'internal' : 'other';
}
