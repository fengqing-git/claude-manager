import { useTranslation } from 'react-i18next';
import type { PluginEventSeen, PluginUsage } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { preciseTime } from './devClock';
import { Quiet } from './UsagePanel';
import styles from './UsageViews.module.css';

/** Keys for events that can repeat: the same kind at the same moment counts up. */
function keyed(events: readonly PluginEventSeen[]) {
  const seen = new Map<string, number>();
  return events.map((event) => {
    const base = `${event.at} ${event.kind}`;
    const count = (seen.get(base) ?? 0) + 1;
    seen.set(base, count);
    return { key: `${base} ${count}`, event };
  });
}

/** The events the plugin was sent, newest first: their kind and time, never what they held. */
export function EventsView({ usage }: { usage: PluginUsage }) {
  const { t } = useTranslation();
  const { locale } = useFormat();
  if (usage.events.length === 0) return <Quiet>{t('devTools.events.empty')}</Quiet>;
  return (
    <div className={styles.card}>
      <table className={styles.table}>
        <caption className="visually-hidden">{t('devTools.views.events')}</caption>
        <thead>
          <tr>
            <th scope="col" className={styles.time}>
              {t('devTools.events.time')}
            </th>
            <th scope="col">{t('devTools.events.kind')}</th>
          </tr>
        </thead>
        <tbody>
          {keyed(usage.events).map(({ key, event }) => (
            <tr key={key}>
              <td className={styles.time}>{preciseTime(event.at, locale)}</td>
              <td className={styles.code}>{event.kind}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
