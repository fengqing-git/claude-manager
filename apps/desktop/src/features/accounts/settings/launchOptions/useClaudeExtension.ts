import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import { CLAUDE_EXTENSION_URL, openAccountBrowser } from '@/ipc/browser';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useClaudeExtensionStatus } from '@/ipc/queries';
import type { InstanceId } from '@/ipc/types';

/**
 * The Claude extension in an account's browser: whether it is there, read again whenever the
 * person comes back to the window (installing it happens in the browser, which sends no event),
 * and opening its store page in that browser.
 */
export function useClaudeExtension(instance: InstanceId) {
  const client = useDaemon();
  const cache = useQueryClient();
  const status = useClaudeExtensionStatus(instance);
  const { refetch } = status;

  useEffect(() => {
    const recheck = () => {
      if (document.visibilityState !== 'hidden') void refetch({ cancelRefetch: false });
    };
    window.addEventListener('focus', recheck);
    document.addEventListener('visibilitychange', recheck);
    return () => {
      window.removeEventListener('focus', recheck);
      document.removeEventListener('visibilitychange', recheck);
    };
  }, [refetch]);

  const install = useMutation({
    mutationFn: () => openAccountBrowser(client, cache, instance, CLAUDE_EXTENSION_URL),
    onSettled: () => void refetch({ cancelRefetch: false }),
  });

  return {
    /** `null` while unknown: not read yet, or the last read failed. */
    isInstalled: status.isError ? null : (status.data?.isInstalled ?? null),
    isChecked: status.isFetched,
    install,
  };
}
