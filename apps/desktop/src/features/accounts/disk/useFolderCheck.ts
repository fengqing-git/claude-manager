import { useCallback, useRef, useState } from 'react';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import type { ApiError, DiskFolderCheck } from '@/ipc/types';
import { useDiskError } from './useDiskError';

export interface FolderChoice {
  /** The folder the person picked; the place goes in it. */
  folder: string;
  /** What the daemon found; null while it looks, or when it refused. */
  check: DiskFolderCheck | null;
  error: ApiError | null;
}

/** Picking a folder for sandboxes and having the daemon look at it. */
export function useFolderCheck() {
  const client = useDaemon();
  const host = useHost();
  const readError = useDiskError();
  const [choice, setChoice] = useState<FolderChoice | null>(null);
  const [isBusy, setBusy] = useState(false);
  // An answer about a folder picked before must not replace the newer one.
  const latest = useRef(0);

  /** Asks for a folder and checks it. Null when the person changed their mind. */
  const choose = useCallback(async (): Promise<FolderChoice | null> => {
    const round = ++latest.current;
    setBusy(true);
    try {
      const folder = await host.pickFolder();
      if (!folder) return null;
      setChoice({ folder, check: null, error: null });
      const answer = await client.call('diskLocation.check', { path: folder }).then(
        (check): FolderChoice => ({ folder, check, error: null }),
        (failure: unknown): FolderChoice => ({ folder, check: null, error: readError(failure) }),
      );
      if (round !== latest.current) return null;
      setChoice(answer);
      return answer;
    } finally {
      if (round === latest.current) setBusy(false);
    }
  }, [client, host, readError]);

  const clear = useCallback(() => {
    latest.current += 1;
    setChoice(null);
    setBusy(false);
  }, []);

  return { choice, isBusy, choose, clear };
}
