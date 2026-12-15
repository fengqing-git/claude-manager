import { Navigate } from '@tanstack/react-router';
import type { ReactNode } from 'react';
import { useInstalledPlugins } from './data/useInstalledPlugins';
import { useStoreStatus } from './data/useStoreStatus';

/**
 * Whether the store's pages have anything to show: the store open to this member, or plugins
 * installed here, which stay in reach while signed out.
 */
export function useStoreReach() {
  const status = useStoreStatus();
  const installed = useInstalledPlugins();
  return {
    isOpen: status.open,
    isReachable: status.open || installed.list.length > 0,
    isKnown: status.isKnown && installed.isLoaded,
  };
}

/**
 * The store's pages open while the store is open to this member or plugins are installed
 * here; an address typed in or left over from before goes to the accounts otherwise.
 */
export function StoreGate({ children }: { children: ReactNode }) {
  const reach = useStoreReach();
  if (reach.isReachable) return children;
  return reach.isKnown ? <Navigate to="/accounts" replace /> : null;
}
