import { useStoreStatus } from '@/features/store/data/useStoreStatus';

/**
 * Whether the store said it isn't open to the member signed in. `open` alone can't tell: it is
 * false too while nobody is signed in, before the store ever answered, and in a window that
 * shows another computer.
 */
export function useIsStoreClosed(): boolean {
  const { open, isAnswered } = useStoreStatus();
  return isAnswered === true && !open;
}
