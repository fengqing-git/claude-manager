import { useMemo } from 'react';
import { useAgySupport } from '@/features/agyAccount/useAgySupport';
import { useCodexSupport } from '@/features/codexAccount/useCodexSupport';
import type { Provider } from '@/ipc/types';
import { PROVIDERS } from '../provider';

/**
 * Whose agents the background service runs, always in the same order: Claude, and each other one
 * as soon as it says so. Nothing is offered of one that is not among them.
 */
export function useSupportedProviders(): readonly Provider[] {
  const codex = useCodexSupport();
  const antigravity = useAgySupport();
  return useMemo(() => {
    const runs: Record<Provider, boolean> = { claude: true, codex, antigravity };
    return PROVIDERS.filter((provider) => runs[provider]);
  }, [codex, antigravity]);
}
