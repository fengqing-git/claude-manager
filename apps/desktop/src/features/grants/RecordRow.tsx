import { ChevronRight } from 'lucide-react';
import { Fragment, type ReactNode, useId } from 'react';
import { Button, Disclosure, DisclosurePanel } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { UserAvatar } from '@/features/membership/UserAvatar';
import type { PluginGrantRecord, PluginGrantRefusal } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { lastedOf, namesOf, reasonText, refusedText } from './grantText';
import styles from './RecordRow.module.css';

/** What happened, and when; its day too, once that is another than the request's. */
function Step({ at, from, children }: { at: string; from: string; children: ReactNode }) {
  const format = useFormat();
  return (
    <li className={styles.step}>
      <span>{children}</span>
      <time className={styles.time} dateTime={at} title={format.dateTime(at)}>
        {format.clock(at, Date.parse(from))}
      </time>
    </li>
  );
}

function Blocked({ calls }: { calls: readonly PluginGrantRefusal[] }) {
  const { t } = useTranslation();
  const titleId = useId();
  return (
    <section className={styles.blocked} aria-labelledby={titleId}>
      <h4 id={titleId} className={styles.blockedTitle}>
        {t('grants.log.blockedCalls')}
      </h4>
      <ul className={styles.calls}>
        {calls.map(({ method, count }) => {
          const words = refusedText(method, t);
          return (
            <li key={method} className={styles.call}>
              {words && <span>{words}</span>}
              <code className={styles.method}>{method}</code>
              <span className={styles.time}>{t('grants.log.times', { count })}</span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

export interface RecordRowProps {
  record: PluginGrantRecord;
  now: number;
  /** How it stands, in place of how it ended, while it is still open. */
  status?: ReactNode;
  /** What can be done about it, in place of its time. */
  action?: ReactNode;
}

/**
 * One session on this computer: who, through which plugin, how long and why it ended. Opened, it
 * says each step with its time, and what this computer kept to itself.
 */
export function RecordRow({ record, now, status, action }: RecordRowProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const { peer, plugin } = namesOf(record);
  const lasted = lastedOf(record);
  const blocked = record.refused.reduce((sum, { count }) => sum + count, 0);
  const facts: [string, ReactNode][] = [['plugin', <bdi key="plugin">{plugin}</bdi>]];
  if (lasted !== null) facts.push(['lasted', format.duration(lasted)]);
  facts.push(['state', status ?? reasonText(record, t)]);
  if (blocked > 0) facts.push(['blocked', t('grants.log.blocked', { count: blocked })]);
  return (
    <li className={styles.record}>
      <Disclosure className={styles.disclosure} data-never-started={!record.startedAt || undefined}>
        <div className={styles.head}>
          <Button slot="trigger" className={styles.trigger}>
            <UserAvatar
              user={{ id: record.peerLabel, email: '', username: peer }}
              size={32}
              className={styles.avatar}
            />
            <span className={styles.text}>
              <bdi className={styles.peer}>{peer}</bdi>
              <span className={styles.facts}>
                {facts.map(([key, fact], index) => (
                  <Fragment key={key}>
                    {index > 0 && ' · '}
                    <span className={styles.fact}>{fact}</span>
                  </Fragment>
                ))}
              </span>
            </span>
            {!action && (
              <time
                className={styles.time}
                dateTime={record.requestedAt}
                title={format.dateTime(record.requestedAt)}
              >
                {format.clock(record.requestedAt, now)}
              </time>
            )}
            <ChevronRight className={styles.chevron} aria-hidden="true" />
          </Button>
          {action && <span className={styles.action}>{action}</span>}
        </div>
        <DisclosurePanel className={styles.panel}>
          <div className={styles.details}>
            <ol className={styles.steps}>
              <Step at={record.requestedAt} from={record.requestedAt}>
                {t('grants.log.requested')}
              </Step>
              {record.allowedAt && (
                <Step at={record.allowedAt} from={record.requestedAt}>
                  {t('grants.log.allowed')}
                </Step>
              )}
              {record.startedAt && (
                <Step at={record.startedAt} from={record.requestedAt}>
                  {t('grants.log.started')}
                </Step>
              )}
              {record.endedAt && (
                <Step at={record.endedAt} from={record.requestedAt}>
                  {reasonText(record, t)}
                </Step>
              )}
            </ol>
            {blocked > 0 && <Blocked calls={record.refused} />}
          </div>
        </DisclosurePanel>
      </Disclosure>
    </li>
  );
}
