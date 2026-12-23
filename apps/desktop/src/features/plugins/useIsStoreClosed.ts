import { useStoreStatus } from '@/features/store/data/useStoreStatus';
import type { DevAccess } from '@/ipc/types';
import { useDevStatus } from './developer/useDevStatus';

/** What the store itself said of the member, rather than what stands until it answers. */
const ANSWERS: ReadonlySet<DevAccess> = new Set(['developer', 'suspended', 'notDeveloper']);

/**
 * Whether the store said it isn't open to the member signed in. Its status alone can't tell: it
 * reads as closed too while nobody is signed in, before the store ever answered, and in a window
 * that shows another computer.
 */
export function useIsStoreClosed(): boolean {
  const { open, isKnown } = useStoreStatus();
  const access = useDevStatus().data?.access;
  return isKnown && !open && access !== undefined && ANSWERS.has(access);
}
