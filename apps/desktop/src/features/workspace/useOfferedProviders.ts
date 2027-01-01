import { useSupportedProviders } from '@/features/claudeChat/engine/useSupportedProviders';
import { providersOf } from '@/features/claudeChat/provider';
import type { InstanceView, Provider } from '@/ipc/types';

/**
 * Whom a new conversation in the account can be with, always in the same order: those the
 * background service says it runs, and `usual`, whom it would be with anyway. Until it says so of
 * more than one, `usual` alone.
 */
export function useOfferedProviders(view: InstanceView, usual: Provider): readonly Provider[] {
  const supported = useSupportedProviders();
  if (supported.length < 2) return [usual];
  return providersOf(view.instance).filter((each) => each === usual || supported.includes(each));
}
