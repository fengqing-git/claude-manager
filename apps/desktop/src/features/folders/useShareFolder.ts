import { useState } from 'react';
import { toApiError } from '@/ipc/errors';
import { useFolderMutation } from '@/ipc/mutations';
import type { ApiError, FolderView, InstanceId } from '@/ipc/types';

export interface ShareRequest {
  path: string;
  instanceIds: InstanceId[];
}

/**
 * Shares a folder and keeps the request that failed, so an overlap can be resolved by
 * sharing the enclosing folder or replacing the folders inside, after the person agrees.
 */
export function useShareFolder(
  onShared?: (folder: FolderView) => void,
  initialFailure: { request: ShareRequest; error: ApiError } | null = null,
) {
  const [failed, setFailed] = useState(initialFailure);
  const add = useFolderMutation('folder.add', {
    onSuccess(folder) {
      setFailed(null);
      onShared?.(folder);
    },
  });

  const share = (request: ShareRequest, options: { replace?: boolean } = {}) => {
    setFailed(null);
    add.mutate(
      { path: request.path, instances: request.instanceIds, replace: options.replace },
      { onError: (error) => setFailed({ request, error: toApiError(error) }) },
    );
  };

  return {
    share,
    isSharing: add.isPending,
    failure: failed,
    clearFailure: () => setFailed(null),
    /** The enclosing shared folder, for `folder_inside_shared`. */
    shareOuter: () => {
      const outer = failed?.error.params?.folder;
      if (failed && outer) share({ ...failed.request, path: outer });
    },
    /** Shares the folder anyway, replacing the shared folders inside it. */
    replaceInner: () => {
      if (failed) share(failed.request, { replace: true });
    },
  };
}
