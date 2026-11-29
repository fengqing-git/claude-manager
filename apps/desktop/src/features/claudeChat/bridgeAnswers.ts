// Requests the view sends with an id of its own, each settled by the answer that names it.
import { hasBridge, send } from './bridgeRegistry';
import type { BridgeCommand, BridgeMessage, ChatEvent } from './protocol';
import { requestIdOf } from './requestIds';

/** A fill not answered by then is taken as unavailable: the text is pasted instead. */
const FILL_TIMEOUT_MS = 5000;

/** What answers each request the view sends with an id of its own. */
export interface Answers {
  list_files: Extract<BridgeMessage, { type: 'files' | 'files_failed' }>;
  notes_folder: Extract<BridgeMessage, { type: 'notes_folder' | 'notes_failed' }>;
  fill_prompt: Extract<ChatEvent, { kind: 'prompt_filled' }>;
  stop_task: Extract<ChatEvent, { kind: 'task_stop' }>;
  set_fast: Extract<ChatEvent, { kind: 'fast' }>;
  set_output_style: Extract<ChatEvent, { kind: 'output_style' }>;
  switch_model: Extract<ChatEvent, { kind: 'model' }>;
  switch_effort: Extract<ChatEvent, { kind: 'effort' }>;
  reconnect_mcp: Extract<ChatEvent, { kind: 'mcp_reconnect' }>;
}

export type Asked = keyof Answers;
type WithoutId<T> = T extends unknown ? Omit<T, 'requestId'> : never;
export type Question<T extends Asked> = WithoutId<Extract<BridgeCommand, { type: T }>>;

const ID_PREFIXES: Readonly<Record<Asked, string>> = {
  list_files: 'f',
  notes_folder: 'n',
  fill_prompt: 'p',
  stop_task: 's',
  set_fast: 'm',
  set_output_style: 'm',
  switch_model: 'm',
  switch_effort: 'm',
  reconnect_mcp: 'c',
};

interface Waiter {
  type: Asked;
  timer: number;
  settle(answer: unknown): void;
}

const answerWaiters = new Map<string, Waiter>();
let nextRequest = 1;

const waiterKey = (tabId: string, requestId: string) => `${tabId}\n${requestId}`;

/**
 * Sends a request that carries an id of its own and resolves to its answer. Null when the tab
 * has no bridge, no answer came in `timeoutMs`, or the session ended first.
 */
export function requestAnswer<T extends Asked>(
  tabId: string,
  question: Question<T> & { type: T },
  timeoutMs: number,
): Promise<Answers[T] | null> {
  if (!hasBridge(tabId)) return Promise.resolve(null);
  const { type } = question;
  const requestId = requestIdOf(ID_PREFIXES[type], nextRequest++);
  const key = waiterKey(tabId, requestId);
  return new Promise((resolve) => {
    const settle = (answer: unknown) => {
      window.clearTimeout(answerWaiters.get(key)?.timer);
      answerWaiters.delete(key);
      resolve(answer as Answers[T] | null);
    };
    answerWaiters.set(key, {
      type,
      timer: window.setTimeout(() => settle(null), timeoutMs),
      settle,
    });
    send(tabId, { ...question, requestId } as BridgeCommand);
  });
}

/** Hands an answer to whoever asked; false when nobody waits for it, or for one of that kind. */
export function settleAnswer(
  tabId: string,
  type: Asked,
  requestId: string,
  answer: unknown,
): boolean {
  const waiter = answerWaiters.get(waiterKey(tabId, requestId));
  if (waiter?.type !== type) return false;
  waiter.settle(answer);
  return true;
}

const ANSWER_EVENTS: Partial<Record<ChatEvent['kind'], Asked>> = {
  prompt_filled: 'fill_prompt',
  task_stop: 'stop_task',
  fast: 'set_fast',
  output_style: 'set_output_style',
  model: 'switch_model',
  effort: 'switch_effort',
  mcp_reconnect: 'reconnect_mcp',
};

/**
 * Answers go to their waiters before the store sees them. A `/fast` answer nobody waits for any
 * more says where the CLI now stands, as one the person typed would. With `isHanded` false the
 * answer reaches no waiter: a replay of lines this app already took in.
 */
export function routeAnswer(tabId: string, event: ChatEvent, isHanded = true): ChatEvent {
  const type = ANSWER_EVENTS[event.kind];
  if (!type || !('requestId' in event) || event.requestId === null) return event;
  const isTaken = isHanded && settleAnswer(tabId, type, event.requestId, event);
  return !isTaken && event.kind === 'fast' ? { ...event, requestId: null } : event;
}

export function abandonAnswers(tabId: string): void {
  const prefix = waiterKey(tabId, '');
  for (const [key, waiter] of answerWaiters) {
    if (key.startsWith(prefix)) waiter.settle(null);
  }
}

export type FillOutcome = 'filled' | 'dialog' | 'draft' | 'unavailable';

/**
 * Writes the terminal's box through the plugin, as typing would. `dialog` and `draft` (something
 * is already written there) mean it was not; `unavailable` means the plugin could not say, and
 * the caller pastes the text instead.
 */
export async function fillPrompt(
  tabId: string,
  text: string,
  mode: 'replace' | 'append',
): Promise<FillOutcome> {
  const answer = await requestAnswer(tabId, { type: 'fill_prompt', text, mode }, FILL_TIMEOUT_MS);
  if (!answer) return 'unavailable';
  if (answer.isFilled) return 'filled';
  return answer.refusal === 'dialog' || answer.refusal === 'draft' ? answer.refusal : 'unavailable';
}

const imageWaiters = new Map<string, (path: string | null) => void>();

export function settleImage(
  tabId: string,
  message: { type: string; id: string; path?: string },
): void {
  const key = `${tabId}/${message.id}`;
  imageWaiters.get(key)?.(message.path ?? null);
  imageWaiters.delete(key);
}

/** Saves an image in Linux and resolves to its path there; null if it could not be saved. */
export function uploadImage(tabId: string, id: string, ext: string, data: string) {
  return new Promise<string | null>((resolve) => {
    if (!hasBridge(tabId)) {
      resolve(null);
      return;
    }
    imageWaiters.set(`${tabId}/${id}`, resolve);
    send(tabId, { type: 'image', id, ext, data });
  });
}
