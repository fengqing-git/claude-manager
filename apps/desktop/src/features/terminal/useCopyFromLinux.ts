import { useCallback, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useHost } from '@/ipc/DaemonProvider';
import { isWindows } from '@/lib/platform';
import { showToast, toastQueue } from '@/ui/Toast';

/** The latest copy's toast; a new copy replaces it instead of stacking up. */
let shownToast: string | null = null;

/**
 * Puts what Claude Code copied in Linux on this computer's clipboard and says so. Stable
 * across renders, so terminal sessions can keep it; it always uses the current language.
 */
export function useCopyFromLinux(): (text: string) => void {
  const host = useHost();
  const { t } = useTranslation();
  const showError = useErrorToast();
  const latest = useRef({ host, t, showError });
  latest.current = { host, t, showError };

  return useCallback((text: string) => {
    latest.current.host.copyText(text).then(
      () => {
        const key = isWindows() ? 'terminal.windows.copiedFromLinux' : 'terminal.copiedFromLinux';
        if (shownToast) toastQueue.close(shownToast);
        shownToast = showToast({ title: latest.current.t(key), tone: 'success' });
      },
      (error: unknown) => latest.current.showError(error),
    );
  }, []);
}
