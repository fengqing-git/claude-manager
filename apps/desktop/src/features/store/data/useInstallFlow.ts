import { useMutation, useQuery } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { opensChats } from '@/features/plugins/folders/pluginFolders';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { showToast } from '@/ui/Toast';
import { useInstallProgress, useProgressStore } from './installProgress';
import { storeKeys } from './storeKeys';

/** Where the plugin goes: its accounts, and the folders the conversations it opens may read. */
export interface InstallChoice {
  accounts: readonly string[];
  folders: readonly string[];
}

/**
 * The install panel's work: the background service fetches the signed package document and
 * checks it, the panel shows what that document allows, and one press installs it. An install
 * goes on when the panel is closed; if it then fails, a notice says so.
 */
export function useInstallFlow(slug: string, isOpen: boolean, name: string) {
  const { t } = useTranslation();
  const client = useDaemon();
  const language = currentLanguage();
  const isShown = useRef(true);
  useEffect(() => {
    isShown.current = true;
    return () => {
      isShown.current = false;
    };
  }, []);
  const preview = useQuery({
    queryKey: storeKeys.preview(slug, language),
    queryFn: () => client.call('plugin.preview', { slug, language }),
    enabled: isOpen,
    staleTime: 0,
    gcTime: 60_000,
    retry: false,
  });
  const install = useMutation({
    mutationKey: storeKeys.install(slug),
    mutationFn: ({ accounts, folders }: InstallChoice) => {
      const plan = preview.data;
      if (!plan) throw new Error('No package to install yet');
      return client.call('plugin.install', {
        slug,
        package: plan.package,
        accounts: plan.kind === 'account' ? [...accounts] : [],
        folders: opensChats(plan.abilities) ? [...folders] : [],
      });
    },
    onSettled: () => useProgressStore.getState().clear(slug),
    onError: (error) => {
      const apiError = toApiError(error);
      if (isShown.current) {
        // The store published a new build since the panel opened: show what that one does.
        if (apiError.code === 'conflict') void preview.refetch();
        return;
      }
      if (apiError.code === 'cancelled') return;
      showToast({
        tone: 'error',
        title: t('store.install.failed', { name }),
        description: describeError(apiError, currentLanguage()).title,
      });
    },
  });
  const cancel = useMutation({
    mutationFn: () => client.call('plugin.cancel', { slug }),
  });
  return { preview, install, cancel, progress: useInstallProgress(slug) };
}
