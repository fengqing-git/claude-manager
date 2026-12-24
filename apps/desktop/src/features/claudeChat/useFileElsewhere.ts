import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { showToast } from '@/ui/Toast';

/**
 * A window that shows another computer can open none of its files: they are not on this one, and
 * the shell refuses. Says whose computer it is on, the file or the folder; null in Claude Manager
 * itself.
 */
export function useFileElsewhere(what: 'file' | 'folder' = 'file'): (() => void) | null {
  const { t } = useTranslation();
  const label = useLinkedWindow()?.bannerLabel;
  return useMemo(() => {
    if (label === undefined) return null;
    return () => {
      showToast({
        title: t(
          what === 'folder' ? 'chat.links.folderElsewhereTitle' : 'chat.links.elsewhereTitle',
          { label },
        ),
        description: t('chat.links.elsewhere'),
        tone: 'warn',
      });
    };
  }, [label, what, t]);
}
