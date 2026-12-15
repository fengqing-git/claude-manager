import { useTranslation } from 'react-i18next';
import type { PluginUsage } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { Quiet } from './UsagePanel';
import styles from './UsageViews.module.css';

/**
 * Each method the plugin called, the most called first: how often, how often it was refused and
 * with which error, and how often it was held back for calling too often.
 */
export function AbilitiesView({ usage }: { usage: PluginUsage }) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow();
  if (usage.methods.length === 0) return <Quiet>{t('devTools.abilities.empty')}</Quiet>;
  return (
    <div className={styles.stack}>
      <p className={styles.since}>
        {t('devTools.usage.since', { time: format.clock(usage.since, now) })}
      </p>
      <div className={styles.card}>
        <table className={styles.table}>
          <caption className="visually-hidden">{t('devTools.views.abilities')}</caption>
          <thead>
            <tr>
              <th scope="col">{t('devTools.abilities.method')}</th>
              <th scope="col" className={styles.number}>
                {t('devTools.abilities.calls')}
              </th>
              <th scope="col" className={styles.number}>
                {t('devTools.abilities.denied')}
              </th>
              <th scope="col" className={styles.number}>
                {t('devTools.abilities.rateLimited')}
              </th>
            </tr>
          </thead>
          <tbody>
            {usage.methods.map((method) => {
              const denied = method.denied.reduce((sum, denial) => sum + denial.count, 0);
              return (
                <tr key={method.method}>
                  <th scope="row">
                    <span className={styles.code}>{method.method}</span>
                    {method.denied.length > 0 && (
                      <ul className={styles.reasons}>
                        {method.denied.map((denial) => (
                          <li key={denial.reason}>
                            <span className={styles.code}>{denial.reason}</span>{' '}
                            {t('devTools.times', { count: denial.count })}
                          </li>
                        ))}
                      </ul>
                    )}
                  </th>
                  <td className={styles.number}>{format.number(method.calls)}</td>
                  <td className={styles.number} data-tone={denied > 0 ? 'danger' : 'quiet'}>
                    {format.number(denied)}
                  </td>
                  <td
                    className={styles.number}
                    data-tone={method.rateLimited > 0 ? 'warn' : 'quiet'}
                  >
                    {format.number(method.rateLimited)}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
}
