import { useEffect, useRef, useState } from 'react';
import { useChatStore } from './chatStore';

/** Long enough for the animations in the stylesheets to finish. */
const FLASH_MS = 1600;

/** True for a moment after Ultracode turns on; opening a tab where it is already on doesn't count. */
export function useUltracodeFlash(tabId: string): boolean {
  const isOn = useChatStore((state) => state.chats[tabId]?.isUltracode === true);
  const [isFlashing, setIsFlashing] = useState(false);
  const wasOn = useRef(isOn);

  useEffect(() => {
    const turnedOn = isOn && !wasOn.current;
    wasOn.current = isOn;
    if (!isOn) setIsFlashing(false);
    if (!turnedOn) return;
    setIsFlashing(true);
    const timer = window.setTimeout(() => setIsFlashing(false), FLASH_MS);
    return () => window.clearTimeout(timer);
  }, [isOn]);

  return isFlashing;
}
