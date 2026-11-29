import { useEffect, useRef, useState } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError, ProxyLinkPreview } from '@/ipc/types';

/** Typed text waits this long for the next key before it is read. */
export const TYPING_PAUSE_MS = 450;

export type LinkReading =
  | { state: 'idle' }
  | { state: 'reading' }
  | { state: 'failed'; error: ApiError };

/**
 * Asks the background service what a link describes: a paste at once, typing after a pause.
 * Only the latest request counts; an earlier one resolves to null.
 */
export function useLinkReader() {
  const client = useDaemon();
  const [reading, setReading] = useState<LinkReading>({ state: 'idle' });
  const latest = useRef(0);
  const timer = useRef(0);

  useEffect(() => () => window.clearTimeout(timer.current), []);

  const reset = () => {
    latest.current += 1;
    window.clearTimeout(timer.current);
    setReading({ state: 'idle' });
  };

  const read = (link: string, isPaste: boolean): Promise<ProxyLinkPreview | null> => {
    reset();
    const request = latest.current;
    setReading({ state: 'reading' });
    const ask = async () => {
      try {
        const preview = await client.call('proxy.parseLink', { link });
        if (request !== latest.current) return null;
        setReading({ state: 'idle' });
        return preview;
      } catch (error) {
        if (request !== latest.current) return null;
        setReading({ state: 'failed', error: toApiError(error) });
        return null;
      }
    };
    if (isPaste) return ask();
    return new Promise((resolve) => {
      timer.current = window.setTimeout(() => resolve(ask()), TYPING_PAUSE_MS);
    });
  };

  return { reading, read, reset };
}
