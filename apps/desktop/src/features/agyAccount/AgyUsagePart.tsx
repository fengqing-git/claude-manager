import { CircleAlert } from 'lucide-react';
import { Meter } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { meterSentence, resetShort, valueWords, windowLabel } from '@/features/quota/barWords';
import { QuotaTrack } from '@/features/quota/QuotaTrack';
import type { QuotaBar } from '@/features/quota/quotaBars';
import { useInstanceQuota } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { usePageSeen } from '@/lib/pageVisibility';
import { useFormat, useNow } from '@/lib/useFormat';
import { SettingsRow } from '@/ui/SettingsGroup';
import { SettingsPart } from '@/ui/SettingsPart';
import styles from './AgyUsagePart.module.css';
import { agyStage } from './agyModel';
import { agyQuotaGroups, agyQuotaOf, quotaGroupName } from './agyQuota';

function Window({ bar, now }: { bar: QuotaBar; now: number }) {
  const { t } = useTranslation();
  const format = useFormat();
  const relative = (at: number) => format.relative(at, now);
  return (
    <Meter
      className={styles.window}
      data-tone={bar.tone}
      data-stale={bar.isStale || undefined}
      value={bar.percent ?? 0}
      aria-label={windowLabel(t, bar)}
      valueLabel={meterSentence(t, bar, now, format.locale, relative)}
    >
      <span aria-hidden="true">{windowLabel(t, bar)}</span>
      <QuotaTrack bar={bar} />
      <span className={styles.value} aria-hidden="true">
        {valueWords(t, bar)}
      </span>
      <span className={styles.reset} aria-hidden="true">
        {resetShort(t, bar, now, format.locale)}
      </span>
    </Meter>
  );
}

/**
 * How much of its limits a Google account has used, for each group of models that shares its own.
 * With a key there is nothing to read, which is said instead of a zero.
 */
export function AgyUsagePart({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const format = useFormat();
  const isSeen = usePageSeen();
  const { data } = useInstanceQuota(view.instance.id, isSeen);
  const now = useNow(15_000, isSeen);
  const stage = agyStage(view);
  if (stage !== 'apiKey' && stage !== 'account') return null;
  const quota = stage === 'account' ? agyQuotaOf(data) : null;
  const groups = quota ? agyQuotaGroups(quota, now) : [];
  const readAt = quota?.readAt ? Date.parse(quota.readAt) : null;
  const isOld = groups.some(({ bars }) => bars.some(({ isStale }) => isStale));
  return (
    <SettingsPart
      title={t('agy.account.usage.title')}
      footer={
        isOld && readAt !== null
          ? t('quota.read', { time: format.relative(readAt, now) })
          : undefined
      }
    >
      {stage === 'apiKey' ? (
        <SettingsRow
          label={t('agy.account.usage.none')}
          description={t('agy.account.usage.noneHint')}
        />
      ) : groups.length === 0 ? (
        <SettingsRow label={t('agy.account.usage.unread')} />
      ) : (
        groups.map((group) => {
          const name = quotaGroupName(t, group);
          return (
            <SettingsRow key={group.id}>
              {/* biome-ignore lint/a11y/useSemanticElements: a fieldset holds form controls; this is text. */}
              <div role="group" aria-label={name} className={styles.group}>
                <span className={styles.name} aria-hidden="true">
                  {name}
                </span>
                <div className={styles.windows}>
                  {group.isReached && (
                    <p className={styles.reached}>
                      <CircleAlert aria-hidden="true" />
                      {t('quota.limit.unnamed')}
                    </p>
                  )}
                  {group.bars.map((bar) => (
                    <Window key={bar.key} bar={bar} now={now} />
                  ))}
                </div>
              </div>
            </SettingsRow>
          );
        })
      )}
    </SettingsPart>
  );
}
