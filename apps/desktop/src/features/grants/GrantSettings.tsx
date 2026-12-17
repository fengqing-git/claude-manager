import { History } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import shared from '@/features/settings/sections/settings.module.css';
import { toApiError } from '@/ipc/errors';
import type { PluginGrant, PluginGrantRecord } from '@/ipc/types';
import { SkeletonRows } from '@/lib/motion/SkeletonRows';
import { useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import styles from './GrantSettings.module.css';
import { RecordRow } from './RecordRow';
import { SessionClock } from './SessionClock';
import { useEndGrant } from './useEndGrant';
import { useGrantLog, useGrants } from './useGrants';

/** As many as show at first; the rest on request. */
const SHOWN = 20;

/** The session there is now: how it stands, and the way to end it. */
function OpenGrant({
  grant,
  record,
  now,
}: {
  grant: PluginGrant;
  record: PluginGrantRecord | undefined;
  now: number;
}) {
  const { t } = useTranslation();
  const { isEnding, end } = useEndGrant(grant);
  const { state, connected, startedAt } = grant;
  const isActive = state === 'active';
  return (
    <RecordRow
      record={{ ...grant, connections: 0, refused: [], ...record }}
      now={now}
      status={
        <>
          {t(`grants.log.${isActive && !connected ? 'away' : state}`)}
          {isActive && startedAt && (
            <>
              {' · '}
              <SessionClock since={startedAt} />
            </>
          )}
        </>
      }
      action={
        // While it asks, its own dialog is over the page.
        state !== 'asking' && (
          <Button size="small" isPending={isEnding} onPress={end}>
            {isActive ? t('grants.bar.end') : t('grants.log.withdraw')}
          </Button>
        )
      }
    />
  );
}

/**
 * 「設定 › 授權紀錄」: every time a plugin asked to let someone operate this computer, newest
 * first: who, how it was answered, how long it lasted, why it ended, and what was blocked. The
 * one under way stands above the rest, with the way to end it.
 */
export function GrantSettings() {
  const { t } = useTranslation();
  const now = useNow(60_000);
  const grant = useGrants()[0];
  const log = useGrantLog();
  const [showsAll, setShowsAll] = useState(false);

  if (!log.data) {
    return log.error ? (
      <ErrorNotice
        error={toApiError(log.error)}
        title={t('grants.log.loadFailed')}
        extraActions={[
          { id: 'retry', label: t('common.retry'), onPress: () => void log.refetch() },
        ]}
      />
    ) : (
      <SkeletonRows label={t('grants.log.loading')} lead="avatar" rows={4} />
    );
  }

  const past = log.data.filter(({ id }) => id !== grant?.id);
  const shown = showsAll ? past : past.slice(0, SHOWN);
  return (
    <div className={shared.stack}>
      {grant && (
        <SettingsGroup title={t('grants.log.now')} asList>
          <OpenGrant
            key={grant.id}
            grant={grant}
            record={log.data.find(({ id }) => id === grant.id)}
            now={now}
          />
        </SettingsGroup>
      )}
      {past.length > 0 && (
        <SettingsGroup title={grant ? t('grants.log.past') : undefined} asList>
          {shown.map((record) => (
            <RecordRow key={record.id} record={record} now={now} />
          ))}
        </SettingsGroup>
      )}
      {shown.length < past.length && (
        <Button className={styles.all} onPress={() => setShowsAll(true)}>
          {t('grants.log.showAll', { count: past.length })}
        </Button>
      )}
      {!grant && past.length === 0 && (
        <SettingsGroup>
          <SettingsRow>
            <EmptyState
              className={styles.empty}
              headingLevel={3}
              icon={<History />}
              title={t('grants.log.empty')}
              description={t('grants.log.emptyBody')}
            />
          </SettingsRow>
        </SettingsGroup>
      )}
    </div>
  );
}
