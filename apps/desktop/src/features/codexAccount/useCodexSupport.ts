import { CODEX } from '@/features/claudeChat/viewer/chatContract';
import { useChatCapability } from '@/features/claudeChat/viewer/useChatCapability';

/**
 * Whether the background service runs Codex. Until it says so, and with one that never does,
 * nothing of Codex is offered anywhere.
 */
export const useCodexSupport = (): boolean => useChatCapability(CODEX);
