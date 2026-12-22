import { type ReactNode, useId } from 'react';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { placeOf } from '@/features/accounts/disk/places';
import { useDiskLocations, useDiskUsage, useInstances } from '@/ipc/queries';
import type { DiskUsage } from '@/ipc/types';
import { placeName } from '@/lib/diskPlaces';
import { plainPath } from '@/lib/paths';
import { useFormat } from '@/lib/useFormat';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import styles from './AboutSettings.module.css';
import common from './settings.module.css';

/** Shared parts in the order the list shows them. */
const PARTS = [
  'linuxImages',
  'conversations',
  'downloads',
  'logs',
  'trash',
  'other',
] as const satisfies readonly (keyof DiskUsage)[];

export function totalBytes(usage: DiskUsage): number {
  const accounts = usage.accounts.reduce((sum, account) => sum + account.linux, 0);
  return PARTS.reduce((sum, part) => sum + usage[part], accounts);
}

/**
 * A size with a quiet bar against the largest item: a soft placeholder while measuring
 * (`undefined`), a dash when the daemon had nothing for it (`null`).
 */
function Usage({ bytes, largest }: { bytes: number | null | undefined; largest: number }) {
  const format = useFormat();
  if (bytes === undefined) return <span className={styles.placeholder} aria-hidden="true" />;
  if (bytes === null) return <span className={styles.bytes}>—</span>;
  return (
    <>
      <span className={styles.bar} aria-hidden="true">
        <span style={{ width: `${Math.max(1.5, (bytes / largest) * 100)}%` }} />
      </span>
      <span className={styles.bytes}>{format.bytes(bytes)}</span>
    </>
  );
}

interface Row {
  key: string;
  label: ReactNode;
  bytes: number | null | undefined;
  /** Shown instead of the size of a sandbox that can't be reached. */
  missing?: string;
}

/** What Claude Manager takes on its disks: each account, then the parts they share. */
export function DiskUsageGroup() {
  const { t } = useTranslation();
  const format = useFormat();
  const titleId = useId();
  const { data: usage } = useDiskUsage();
  const { data: instances } = useInstances();
  const { data: places } = useDiskLocations();
  const accounts = new Map((usage?.accounts ?? []).map((entry) => [entry.instance, entry]));
  const sizes = [
    ...(usage?.accounts ?? []).map((entry) => entry.linux),
    ...PARTS.map((part) => usage?.[part] ?? 0),
  ];
  const largest = Math.max(1, ...sizes);
  const rows: Row[] = [
    ...(instances ?? []).map((view) => {
      const entry = accounts.get(view.instance.id);
      const place = placeOf(places, view.instance.id);
      return {
        key: view.instance.id,
        label: (
          <span className={common.accountLabel}>
            <AccountAvatar instance={view.instance} />
            <span className={styles.account}>
              <span className={common.accountName}>{view.instance.name}</span>
              {/* The default place goes without saying. */}
              {place?.id && (
                <span className={styles.place} title={plainPath(place.path)}>
                  {`· ${placeName(place.path)}`}
                </span>
              )}
            </span>
          </span>
        ),
        bytes: usage ? (entry ? entry.linux : null) : undefined,
        missing: place?.missing && t(`disks.missing.${place.missing.cause}.status`),
      };
    }),
    // The shared parts appear once measured, so nothing jumps in and out.
    ...PARTS.filter((part) => usage !== undefined && usage[part] > 0).map((part) => ({
      key: part,
      label: t(`settings.about.diskParts.${part}`),
      bytes: usage?.[part],
    })),
  ];

  return (
    <section className={styles.disk} aria-labelledby={titleId} aria-busy={usage === undefined}>
      <header className={styles.diskHeader}>
        <h2 id={titleId} className={styles.diskTitle}>
          {t('settings.about.diskUsage')}
        </h2>
        {usage ? (
          <span className={styles.diskTotal}>
            {t('settings.about.diskUsageTotal', { size: format.bytes(totalBytes(usage)) })}
          </span>
        ) : (
          <span className={styles.diskTotal}>{t('settings.about.diskMeasuring')}</span>
        )}
      </header>
      <SettingsGroup footer={usage?.isPartial ? t('settings.about.diskUsagePartial') : undefined}>
        {rows.map((row) => (
          <SettingsRow key={row.key} label={row.label}>
            <span className={styles.usage}>
              {row.missing ? (
                <span className={styles.missing}>{row.missing}</span>
              ) : (
                <Usage bytes={row.bytes} largest={largest} />
              )}
            </span>
          </SettingsRow>
        ))}
      </SettingsGroup>
    </section>
  );
}
