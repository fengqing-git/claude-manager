import { CircleAlert } from 'lucide-react';
import { Meter } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { quotaGroupName } from '@/features/agyAccount/agyQuota';
import { namedInList, providerName } from '@/features/claudeChat/provider';
import { meterSentence, resetShort, valueWords, windowLabel } from '@/features/quota/barWords';
import { QuotaTrack } from '@/features/quota/QuotaTrack';
import type { QuotaBar } from '@/features/quota/quotaBars';
import { useInstanceQuota } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { usePageSeen } from '@/lib/pageVisibility';
import { useFormat, useNow } from '@/lib/useFormat';
import { classNames } from '@/ui/classNames';
import styles from './AccountQuota.module.css';
import { type BareLimit, type QuotaGroup, quotaGroups } from './quotaGroups';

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

function Limit({ limit }: { limit: BareLimit }) {
  const { t } = useTranslation();
  return (
    <p className={styles.limit}>
      <CircleAlert aria-hidden="true" />
      {t(`quota.limit.${limit}`)}
    </p>
  );
}

/** A line for each group of the agent's models, its name where the agents' are. */
function Parts({ parts, now }: { parts: NonNullable<QuotaGroup['parts']>; now: number }) {
  const { t } = useTranslation();
  return parts.map((part) => (
    // biome-ignore lint/a11y/useSemanticElements: a fieldset holds form controls; this is text.
    <div key={part.id} role="group" className={styles.part} aria-label={quotaGroupName(t, part)}>
      <span className={styles.name} title={quotaGroupName(t, part)} aria-hidden="true">
        {part.id === 'other' && !part.name
          ? t('agy.account.usage.others')
          : quotaGroupName(t, part)}
      </span>
      <div className={styles.windows}>
        {part.isReached && <Limit limit="unnamed" />}
        {part.bars.map((bar) => (
          <Window key={bar.key} bar={bar} now={now} />
        ))}
      </div>
    </div>
  ));
}

function Group({
  group: { provider, bars, parts, limit, readAt, isPaidByUse },
  isNamed,
  isLinuxOff,
  now,
}: {
  group: QuotaGroup;
  isNamed: boolean;
  isLinuxOff: boolean;
  now: number;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  // It may have changed since where nobody can look, or nobody has for long.
  const all = parts ? parts.flatMap((part) => part.bars) : bars;
  const isLastKnown = isLinuxOff || all.some((bar) => bar.isStale);
  return (
    // biome-ignore lint/a11y/useSemanticElements: a fieldset holds form controls; this is text.
    <div
      role="group"
      className={styles.group}
      data-parts={parts ? true : undefined}
      data-by-use={isPaidByUse || undefined}
      aria-label={t('quota.of', { provider: providerName(provider) })}
    >
      {isNamed && (
        <span className={styles.name} aria-hidden="true">
          {providerName(provider)}
        </span>
      )}
      {parts ? (
        <Parts parts={parts} now={now} />
      ) : (
        <div className={styles.windows}>
          {isPaidByUse && <p className={styles.paidByUse}>{t('quota.paidByUse')}</p>}
          {limit && <Limit limit={limit} />}
          {bars.map((bar) => (
            <Window key={bar.key} bar={bar} now={now} />
          ))}
        </div>
      )}
      {isLastKnown && readAt !== null && (
        <span className={styles.read}>
          {t('quota.read', { time: format.relative(readAt, now) })}
        </span>
      )}
    </div>
  );
}

/**
 * How much of its quotas an account has used and when each starts afresh, a line for each of its
 * agents: as last read, with the time where that may be old. One that works with an API has none,
 * and its line says so; nothing for one nobody read anything of.
 */
export function AccountQuota({ view, className }: { view: InstanceView; className?: string }) {
  const { instance, status } = view;
  const isSeen = usePageSeen();
  const { data } = useInstanceQuota(instance.id, isSeen);
  const now = useNow(15_000, isSeen);
  const groups = quotaGroups(view, data, now);
  if (groups.length === 0) return null;
  return (
    <div className={classNames(styles.quota, className)}>
      {groups.map((group) => (
        <Group
          key={group.provider}
          group={group}
          isNamed={namedInList(instance, group.provider) !== null}
          isLinuxOff={status.state.kind !== 'running'}
          now={now}
        />
      ))}
    </div>
  );
}
