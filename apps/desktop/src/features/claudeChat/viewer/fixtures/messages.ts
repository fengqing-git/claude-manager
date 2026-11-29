// Shorthands for both sides of a scenario: the bridge's events as `chatModel` takes them, and
// the bodies of the items the engine makes of them (`translate/`).
import type { ItemBody, ToolCategory } from '@/gen/proto';
import type { BridgeMessage, ChatEvent } from '../../protocol';
import { SESSION } from './daemonLog';

export const user = (text: string, images = 0): ChatEvent => ({
  kind: 'user',
  text,
  origin: 'composer',
  images,
});
export const turnStart = (turn: string, session = SESSION): ChatEvent => ({
  kind: 'turn_start',
  turn,
  session,
});
export const text = (turn: string, block: string, words: string): ChatEvent => ({
  kind: 'text',
  turn,
  block,
  text: words,
});
export const thinking = (turn: string, block: string, words: string): ChatEvent => ({
  kind: 'thinking',
  turn,
  block,
  text: words,
});
export const toolStart = (
  id: string,
  tool: string,
  input: unknown,
  agent: string | null = null,
): ChatEvent => ({ kind: 'tool_start', id, tool, input, agent });
export const toolEnd = (
  id: string,
  over: Partial<Extract<ChatEvent, { kind: 'tool_end' }>> = {},
): ChatEvent => ({
  kind: 'tool_end',
  id,
  isError: false,
  text: '',
  agent: null,
  task: null,
  worktree: null,
  ...over,
});
export const turnEnd = (
  turn: string,
  reason = 'done',
  over: Partial<Extract<ChatEvent, { kind: 'turn_end' }>> = {},
): ChatEvent => ({ kind: 'turn_end', turn, reason, detail: '', ...over });

export const permission = (
  id: string,
  kind: 'permission' | 'question' | 'plan',
  tool: string,
  input: unknown,
  suggestions: Extract<BridgeMessage, { type: 'permission' }>['suggestions'] = [],
): BridgeMessage => ({ type: 'permission', id, kind, tool, input, canRemember: true, suggestions });

/** The engine's item for a call of the main loop as it starts (`started_call`). */
export function toolBody(
  call: string,
  name: string,
  category: ToolCategory,
  input: unknown,
  target?: string,
  group = call,
): Extract<ItemBody, { kind: 'tool' }> {
  return {
    kind: 'tool',
    call,
    name,
    category,
    group,
    ...(target === undefined ? {} : { target }),
    state: 'running',
    isBlocked: false,
    input,
  };
}

export const userBody = (words: string): ItemBody => ({
  kind: 'user',
  text: words,
  images: [],
  fromQueue: false,
});
export const assistantBody = (words: string): ItemBody => ({
  kind: 'assistant',
  text: words,
  isStreaming: true,
});
export const thinkingBody = (words: string): ItemBody => ({
  kind: 'thinking',
  text: words,
  isStreaming: true,
});
export const noticeBody = (code: string, params: Record<string, string> = {}): ItemBody => ({
  kind: 'notice',
  code,
  params,
});

/** Settles a call's item as `ended_call` does. */
export function ended(
  body: ItemBody,
  change: Partial<Extract<ItemBody, { kind: 'tool' }>>,
): ItemBody {
  if (body.kind !== 'tool') throw new Error('not a call');
  return { ...body, state: 'done', output: '', ...change };
}
