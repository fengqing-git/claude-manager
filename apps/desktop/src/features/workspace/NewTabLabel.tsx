import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { tildePath } from '@/lib/paths';
import styles from './NewTabLabel.module.css';
import type { useOpenTab } from './useOpenTab';

export interface NewTabLabelProps {
  tabs: Pick<ReturnType<typeof useOpenTab>, 'nameOf'>;
  /** The folder it opens in; null for "This computer", none to leave it unsaid. */
  folder?: string | null;
  children: ReactNode;
}

/**
 * What a menu item that opens a tab says, with the folder it opens in at the end of the row: in a
 * narrow menu that name gives way first, and the pointer brings up the whole path.
 */
export function NewTabLabel({ tabs, folder, children }: NewTabLabelProps) {
  const { t } = useTranslation();
  if (folder === undefined) return children;
  return (
    <span className={styles.line}>
      <span className={styles.name}>{children}</span>
      <span
        className={styles.place}
        title={folder === null ? t('tabs.thisComputerHint') : tildePath(folder)}
      >
        {folder === null ? t('tabs.thisComputer') : tabs.nameOf(folder)}
      </span>
    </span>
  );
}
