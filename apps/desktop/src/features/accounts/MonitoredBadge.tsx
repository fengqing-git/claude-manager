import { Building2, CreditCard, EyeOff, Folder, Gauge, Power, Sparkle, Tag } from 'lucide-react';
import { useId } from 'react';
import { Button, DialogTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { InstanceStatus, ReceiverPluginStatus } from '@/ipc/types';
import { Popover } from '@/ui/Popover';
import { Tooltip } from '@/ui/Tooltip';
import { DesktopAppIcon } from './desktop/desktopIcon';
import styles from './MonitoredBadge.module.css';
import { failedPlugins, ReceiverPlugins } from './ReceiverPlugins';

const REPORTED = [
  { key: 'power', Icon: Power },
  { key: 'work', Icon: Sparkle },
  { key: 'folders', Icon: Folder },
  { key: 'usage', Icon: Gauge },
  { key: 'plan', Icon: CreditCard },
  { key: 'versions', Icon: Tag },
] as const;

/**
 * 「團隊納管」 beside the name of an account whose Claude seat reports its use to the account
 * provider; pressing it says exactly what goes to the provider and what does not, and which
 * plugins the provider has installed. A failed plugin turns the badge a quiet amber.
 */
export function MonitoredBadge({
  status,
}: {
  status: Pick<InstanceStatus, 'monitored' | 'receiverPlugins'>;
}) {
  const { t } = useTranslation();
  if (!status.monitored) return null;
  const plugins = status.receiverPlugins ?? [];
  const failed = failedPlugins(plugins);
  const separator = t('common.listSeparator');
  const summary = [
    t('monitoring.title'),
    ...(failed > 0 ? [t('monitoring.plugins.problem', { count: failed })] : []),
  ].join(separator);
  return (
    <DialogTrigger>
      <Tooltip content={summary}>
        <Button
          className={styles.badge}
          data-warn={failed > 0 || undefined}
          aria-label={`${summary}${separator}${t('monitoring.show')}`}
        >
          <Building2 aria-hidden="true" className={styles.icon} />
          <span className={styles.text}>{t('monitoring.badge')}</span>
        </Button>
      </Tooltip>
      <Popover
        placement="bottom start"
        aria-label={t('monitoring.title')}
        className={styles.popover}
      >
        <MonitoringDetails plugins={plugins} />
      </Popover>
    </DialogTrigger>
  );
}

function MonitoringDetails({ plugins }: { plugins: readonly ReceiverPluginStatus[] }) {
  const { t } = useTranslation();
  const reportedId = useId();
  return (
    <div className={styles.details}>
      <header className={styles.heading}>
        <span className={styles.glyph} aria-hidden="true">
          <Building2 className={styles.glyphIcon} />
        </span>
        <div className={styles.headingText}>
          <h2 className={styles.title}>{t('monitoring.title')}</h2>
          <p className={styles.lead}>{t('monitoring.managedBy')}</p>
        </div>
      </header>
      <section className={styles.reported} aria-labelledby={reportedId}>
        <h3 id={reportedId} className={styles.listLabel}>
          {t('monitoring.reported')}
        </h3>
        <ul className={styles.list}>
          {REPORTED.map(({ key, Icon }) => (
            <li key={key} className={styles.item}>
              <Icon aria-hidden="true" className={styles.itemIcon} />
              <span>{t(`monitoring.${key}`)}</span>
            </li>
          ))}
        </ul>
      </section>
      <p className={styles.private}>
        <EyeOff aria-hidden="true" className={styles.privateIcon} />
        <span>{t('monitoring.notReported')}</span>
      </p>
      <p className={styles.note}>
        <DesktopAppIcon aria-hidden="true" className={styles.privateIcon} />
        <span>{t('monitoring.desktopApp')}</span>
      </p>
      <ReceiverPlugins plugins={plugins} />
    </div>
  );
}

/** The quiet mark a sidebar row has room for; the row's accessible name says the rest. */
export function MonitoredMark() {
  return (
    <span className={styles.mark}>
      <Building2 aria-hidden="true" className={styles.markIcon} />
    </span>
  );
}
