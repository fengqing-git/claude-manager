import { createContext, useContext } from 'react';

/**
 * Stops the conversation from following its end, as scrolling up does: for something drawn in it
 * that the person opens to read where it stands. Outside a conversation it does nothing.
 */
export const HoldFollowingContext = createContext<() => void>(() => {});

export function useHoldFollowing(): () => void {
  return useContext(HoldFollowingContext);
}
