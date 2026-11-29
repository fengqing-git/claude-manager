import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useInstances } from '@/ipc/queries';
import type { PairedPhone, RemoteActivity } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { Chip } from '@/ui/Chip';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Spinner } from '@/ui/Spinner';
import styles from './PhoneSheet.module.css';
import { remoteKeys } from './useRemoteStatus';

/** The latest few show; the rest of the 50 the daemon keeps are a click away. */
const VISIBLE = 5;

function activityKey(entry: RemoteActivity, index: number): string {
  return `${entry.at}-${entry.action}-${index}`;
}

/** 「最近的操作」: what the phone did here, newest first, without any of what it said. */
export function PhoneActivity({ phone }: { phone: PairedPhone }) {
  const { t } = useTranslation();
  const client = useDaemon();
  const format = useFormat();
  const { data: instances } = useInstances();
  const [showsAll, setShowsAll] = useState(false);
  const query = useQuery({
    queryKey: remoteKeys.activity(phone.id),
    queryFn: () => client.call('remote.activity', { phone: phone.id }),
    refetchOnMount: 'always',
  });
  const names = new Map((instances ?? []).map((view) => [view.instance.id, view.instance.name]));
  const items = query.data ?? [];
  const shown = showsAll ? items : items.slice(0, VISIBLE);

  return (
    <SettingsGroup title={t('settings.phone.activity.title')}>
      {query.isPending && (
        <SettingsRow>
          <span className={styles.quiet}>
            <Spinner size="small" />
            {t('settings.phone.activity.loading')}
          </span>
        </SettingsRow>
      )}
      {query.isError && !query.data && (
        <SettingsRow>
          <span className={styles.problem}>
            {t('settings.phone.activity.loadFailed')}
            <span className={styles.problemHint}>
              {describeError(toApiError(query.error), currentLanguage()).title}
            </span>
          </span>
          <Button size="small" isPending={query.isFetching} onPress={() => void query.refetch()}>
            {t('common.retry')}
          </Button>
        </SettingsRow>
      )}
      {query.data && items.length === 0 && (
        <SettingsRow>
          <span className={styles.quiet}>{t('settings.phone.activity.empty')}</span>
        </SettingsRow>
      )}
      {shown.map((entry, index) => {
        const account = entry.instance ? names.get(entry.instance) : undefined;
        const when = format.clock(entry.at);
        return (
          <SettingsRow
            key={activityKey(entry, index)}
            className={styles.activityRow}
            label={t(`settings.phone.activity.actions.${entry.action}`)}
            description={account ? `${account} · ${when}` : when}
          >
            {entry.outcome !== 'succeeded' && (
              <Chip variant={entry.outcome === 'failed' ? 'danger' : 'warn'}>
                {t(`settings.phone.activity.${entry.outcome}`)}
              </Chip>
            )}
          </SettingsRow>
        );
      })}
      {items.length > VISIBLE && (
        <SettingsRow>
          <span>
            <Button size="small" variant="plain" onPress={() => setShowsAll((value) => !value)}>
              {showsAll
                ? t('settings.phone.activity.showFewer')
                : t('settings.phone.activity.showAll', { count: items.length })}
            </Button>
          </span>
        </SettingsRow>
      )}
    </SettingsGroup>
  );
}
