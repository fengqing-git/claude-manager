import type { TerminalPrompt } from '@/ipc/types';

/** The daemon's title for Claude Code's question about the `ANTHROPIC_API_KEY` that is set. */
const KEY_QUESTION = 'Do you want to use this API key?';

/**
 * What a program asks in its terminal before its conversation begins: whether to trust the folder
 * or to use an API key, or something nobody could read, which has no title.
 */
export type StartPromptKind = 'trust' | 'apiKey' | 'unread';

export function startPromptKind({ title }: TerminalPrompt): StartPromptKind {
  if (title === KEY_QUESTION) return 'apiKey';
  return title ? 'trust' : 'unread';
}
