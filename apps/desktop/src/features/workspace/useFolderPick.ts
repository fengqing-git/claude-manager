import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { InstanceView } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { showToast } from '@/ui/Toast';

/**
 * Asks for a folder and shares it with the account first when it is not yet; where that overlaps
 * a shared one, the sharing sheet asks how. Resolves to the folder, or null when there is none to
 * go to: nothing was chosen, it failed, or the account still does not see it.
 */
export function useFolderPick(view: InstanceView) {
  const { t } = useTranslation();
  const client = useDaemon();
  const host = useHost();
  const dialogs = useDialogs();
  const showError = useErrorToast();
  const { id, name } = view.instance;

  return useCallback(async (): Promise<string | null> => {
    const path = await host.pickFolder();
    if (!path) return null;
    try {
      const check = await client.call('folder.check', { path, instance: id });
      if (!check.isShared) {
        await client.call('folder.add', { path, instances: [id] });
        showToast({
          title: t('workspace.sharedFolder', { folder: baseName(path), name }),
          tone: 'success',
        });
      }
      return path;
    } catch (error) {
      const apiError = toApiError(error);
      if (apiError.code === 'folder_inside_shared' || apiError.code === 'folder_contains_shared') {
        // Sharing more, or replacing shared folders, is the person's call: the sheet asks.
        return new Promise((resolve) =>
          dialogs.open({
            kind: 'shareFolder',
            path,
            instanceIds: [id],
            overlap: apiError,
            onEnd: (shared) => resolve(shared?.folder.instances.includes(id) ? shared.path : null),
          }),
        );
      }
      showError(apiError, { instanceId: id });
      return null;
    }
  }, [client, host, dialogs, showError, id, name, t]);
}
