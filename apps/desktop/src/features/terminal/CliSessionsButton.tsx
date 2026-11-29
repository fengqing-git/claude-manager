import { Sparkle, SquareTerminal, Terminal } from 'lucide-react';
import { Button as AriaButton, DialogTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useSessions } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { useFormat, useNow } from '@/lib/useFormat';
import { Popover } from '@/ui/Popover';
import { Tooltip } from '@/ui/Tooltip';
import styles from './CliSessionsButton.module.css';

/** The tab bar's end: how many sessions run from the Mac's own terminals, listed on click. */
export function CliSessionsButton({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow();
  const { data: sessions } = useSessions(view.instance.id);
  const cli = (sessions ?? []).filter((session) => session.client === 'cli');
  if (cli.length === 0) return null;
  const label = t('tabs.cliSessions', { count: cli.length });
  return (
    <DialogTrigger>
      <Tooltip content={label}>
        <AriaButton className={styles.button} aria-label={label}>
          <Terminal aria-hidden="true" />
          <span className={styles.count} aria-hidden="true">
            {cli.length}
          </span>
        </AriaButton>
      </Tooltip>
      <Popover
        placement="bottom end"
        aria-label={t('tabs.cliSessionsTitle')}
        className={styles.popover}
      >
        <h2 className={styles.title}>{t('tabs.cliSessionsTitle')}</h2>
        <ul className={styles.list}>
          {cli.map((session) => (
            <li key={session.id} className={styles.session}>
              <span className={styles.icon} aria-hidden="true">
                {session.kind === 'claude' ? <Sparkle /> : <SquareTerminal />}
              </span>
              <span className={styles.text}>
                <span className={styles.path} title={tildePath(session.cwd)}>
                  {tildePath(session.cwd)}
                </span>
                <span className={styles.meta}>
                  {session.kind === 'claude'
                    ? t('tabs.sessionKindClaude')
                    : t('tabs.sessionKindShell')}
                  {' · '}
                  <span className="mono">{session.origin}</span>
                  {' · '}
                  {t('tabs.startedAgo', { time: format.relative(session.startedAt, now) })}
                </span>
              </span>
            </li>
          ))}
        </ul>
      </Popover>
    </DialogTrigger>
  );
}
