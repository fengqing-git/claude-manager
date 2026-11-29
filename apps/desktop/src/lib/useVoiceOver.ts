import { useEffect, useState } from 'react';
import { useHost } from '@/ipc/DaemonProvider';

/** Whether VoiceOver is on, checked again whenever the window regains focus. */
export function useVoiceOver(): boolean {
  const host = useHost();
  const [isRunning, setRunning] = useState(false);
  useEffect(() => {
    let isCurrent = true;
    const check = () => {
      host.isVoiceOverRunning().then(
        (running) => {
          if (isCurrent) setRunning(running);
        },
        () => {},
      );
    };
    check();
    window.addEventListener('focus', check);
    return () => {
      isCurrent = false;
      window.removeEventListener('focus', check);
    };
  }, [host]);
  return isRunning;
}
