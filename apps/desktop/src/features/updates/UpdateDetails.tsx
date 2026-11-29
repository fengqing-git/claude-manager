import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { formatDate } from '@/lib/format';
import { useFormat } from '@/lib/useFormat';
import { InstallProgress } from './InstallProgress';
import { ReleaseNotes } from './ReleaseNotes';
import styles from './UpdateDetails.module.css';
import { UpdateProgress } from './UpdateProgress';
import { UpdateWaitStatus } from './UpdateWaitStatus';
import type { AppUpdate } from './useAppUpdate';

/** 「46 MB · 2026年10月20日」: how big the new version is and when it came out. */
export function useReleaseMeta(update: AppUpdate): string | null {
  const { t } = useTranslation();
  const format = useFormat();
  const { latest } = update;
  if (!latest) return null;
  const size = format.bytes(latest.size);
  return latest.publishedAt
    ? t('appUpdate.meta', { size, date: formatDate(latest.publishedAt, format.locale) })
    : size;
}

/**
 * The release notes, then the download's or the install's progress, a wait for turns to end, or
 * what went wrong.
 */
export function UpdateDetails({ update }: { update: AppUpdate }) {
  const { latest, error } = update;
  return (
    <div className={styles.details}>
      {latest?.notes && <ReleaseNotes notes={latest.notes} className={styles.notes} />}
      <UpdateProgress update={update} />
      <InstallProgress update={update} />
      {latest && <UpdateWaitStatus version={latest.version} />}
      {/* The primary button tries again, so the notice carries no retry of its own. */}
      {error && <ErrorNotice error={error} />}
    </div>
  );
}
