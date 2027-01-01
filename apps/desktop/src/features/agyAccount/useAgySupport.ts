import { ANTIGRAVITY } from '@/features/claudeChat/viewer/chatContract';
import { useChatCapability } from '@/features/claudeChat/viewer/useChatCapability';

/**
 * Whether the background service runs Antigravity. Until it says so, and with one that never does,
 * nothing of it is offered anywhere.
 */
export const useAgySupport = (): boolean => useChatCapability(ANTIGRAVITY);
