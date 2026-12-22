import type { TFunction } from 'i18next';
import { TriangleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { DiskFolderCheck } from '@/ipc/types';
import styles from './PlaceWarnings.module.css';

/** What to know before keeping sandboxes in a place, one sentence each; none refuses it. */
export function placeWarnings(check: DiskFolderCheck, t: TFunction): string[] {
  return [
    ...(check.isExternal ? [t('disks.confirm.external')] : []),
    ...(check.isEncrypted === false ? [t('disks.confirm.unencrypted')] : []),
    // Only a disk that is plugged in goes around the folder's own permissions.
    ...(check.isExternal && check.hasOtherUsers ? [t('disks.confirm.otherUsers')] : []),
  ];
}

export function PlaceWarnings({ check }: { check: DiskFolderCheck }) {
  const { t } = useTranslation();
  const warnings = placeWarnings(check, t);
  if (warnings.length === 0) return null;
  return (
    <ul className={styles.warnings}>
      {warnings.map((warning) => (
        <li key={warning} className={styles.warning}>
          <TriangleAlert aria-hidden="true" />
          <span>{warning}</span>
        </li>
      ))}
    </ul>
  );
}
