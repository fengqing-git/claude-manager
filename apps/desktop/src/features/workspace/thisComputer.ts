import { useCallback } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { projectKey } from '@/features/sidebar/projectPaths';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { FolderView, InstanceView } from '@/ipc/types';

// "This computer": a conversation that needs no project. Claude still runs in the account's
// Linux, in a folder of the account's own that the daemon makes and shares on first use, so
// what it leaves there shows up on this computer too.

/** The account's own "This computer" folder, once it has one. */
export function thisComputerOf(
  folders: readonly FolderView[] | undefined,
  instanceId: string,
): FolderView | null {
  return folders?.find((folder) => folder.workspaceOf === instanceId) ?? null;
}

/** An account's "This computer" folder itself: one made inside it is a project like any other. */
export function isThisComputer(path: string, folders: readonly FolderView[] | undefined): boolean {
  const key = projectKey(path);
  return (folders ?? []).some(
    (folder) => folder.workspaceOf != null && projectKey(folder.path) === key,
  );
}

/**
 * Where the account's "This computer" conversations start: made and shared the first time.
 * Resolves to null when that failed, after saying why.
 */
export function useThisComputer(view: InstanceView): () => Promise<string | null> {
  const client = useDaemon();
  const showError = useErrorToast();
  const { id } = view.instance;
  return useCallback(async () => {
    try {
      const folder = await client.call('folder.workspace', { instance: id });
      return folder.path;
    } catch (error) {
      showError(toApiError(error), { instanceId: id });
      return null;
    }
  }, [client, showError, id]);
}
