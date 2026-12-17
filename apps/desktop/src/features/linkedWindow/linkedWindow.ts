import { createContext, useContext } from 'react';
import type { LinkedWindowInfo } from '@/ipc/client';

const LinkedWindowContext = createContext<LinkedWindowInfo | null>(null);

export const LinkedWindowProvider = LinkedWindowContext.Provider;

/** What this window is when it shows another computer; null in Claude Manager itself. */
export function useLinkedWindow(): LinkedWindowInfo | null {
  return useContext(LinkedWindowContext);
}
