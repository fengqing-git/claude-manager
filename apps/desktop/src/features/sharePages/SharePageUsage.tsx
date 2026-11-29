import { TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';
import { Meter } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { SharePageUsage as Usage } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { bytesLevel, formatPageBytes, pagesLevel } from './pageText';
import styles from './SharePageUsage.module.css';

/** A bar that never vanishes into the track once something is stored. */
const SMALLEST_SHOWN = 1.5;

/**
 * How much of the allowance the pages take: a quiet bar that turns amber near the end and red
 * when nothing more fits, and what to do about it then.
 */
export function SharePageUsage({ usage, lead }: { usage: Usage; lead: ReactNode }) {
  const { t } = useTranslation();
  const format = useFormat();
  const bytes = bytesLevel(usage);
  const pages = pagesLevel(usage);
  const share = usage.quotaBytes > 0 ? Math.min(100, (usage.bytes / usage.quotaBytes) * 100) : 100;
  const used = t('sharePages.usage.used', {
    used: formatPageBytes(usage.bytes, format.locale),
    quota: formatPageBytes(usage.quotaBytes, format.locale),
  });
  const count =
    pages === 'normal'
      ? t('sharePages.usage.pages', { count: usage.pages })
      : t('sharePages.usage.pagesOfMax', { count: usage.pages, max: usage.maxPages });
  const note =
    bytes === 'full'
      ? t('sharePages.usage.full')
      : pages === 'full'
        ? t('sharePages.usage.pagesFull')
        : bytes === 'near'
          ? t('sharePages.usage.near')
          : null;
  return (
    <SettingsGroup
      description={lead}
      footer={
        note && (
          <span
            className={styles.note}
            data-level={bytes === 'full' || pages === 'full' ? 'full' : 'near'}
          >
            <TriangleAlert aria-hidden="true" />
            {note}
          </span>
        )
      }
    >
      <SettingsRow>
        <Meter
          value={share}
          valueLabel={`${used} · ${count}`}
          aria-label={t('sharePages.usage.label')}
          className={styles.meter}
        >
          <div className={styles.line}>
            <span className={styles.used}>{used}</span>
            <span className={styles.count} data-level={pages}>
              {count}
            </span>
          </div>
          <div className={styles.track} aria-hidden="true">
            <div
              className={styles.fill}
              data-level={bytes}
              style={{ width: `${usage.bytes > 0 ? Math.max(SMALLEST_SHOWN, share) : 0}%` }}
            />
          </div>
        </Meter>
      </SettingsRow>
    </SettingsGroup>
  );
}
