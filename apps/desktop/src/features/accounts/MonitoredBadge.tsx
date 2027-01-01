import {
  Activity,
  AtSign,
  Building2,
  CreditCard,
  EyeOff,
  Folder,
  Gauge,
  Power,
  ShieldAlert,
  Sparkle,
  Tag,
} from 'lucide-react';
import { useId } from 'react';
import { Button, DialogTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { AGY } from '@/features/agyAccount/agyModel';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import type { InstanceStatus, ReceiverPluginStatus } from '@/ipc/types';
import { Popover } from '@/ui/Popover';
import { Tooltip } from '@/ui/Tooltip';
import { DesktopAppIcon } from './desktop/desktopIcon';
import styles from './MonitoredBadge.module.css';
import { failedPlugins, ReceiverPlugins } from './ReceiverPlugins';

type MonitoredScope = 'account' | 'desktop';

/**
 * What of the account is reported: the whole of it as a seat's, only the conversations of a Claude
 * Desktop on a seat (Claude Code being signed in to an account that is none), or nothing.
 */
export function monitoredScope(
  status: Pick<InstanceStatus, 'monitored' | 'desktopMonitored'>,
): MonitoredScope | null {
  if (status.monitored) return 'account';
  return status.desktopMonitored ? 'desktop' : null;
}

const ICONS = {
  seat: AtSign,
  power: Power,
  presence: Activity,
  'desktopOnly.presence': Activity,
  work: Sparkle,
  refusals: ShieldAlert,
  folders: Folder,
  usage: Gauge,
  plan: CreditCard,
  versions: Tag,
  'desktopOnly.versions': Tag,
} as const;
type Reported = keyof typeof ICONS;

/** What the server passes on to the provider, as docs/monitoring.md and the privacy policy say. */
const PASSED_ON: Record<MonitoredScope, readonly Reported[]> = {
  account: ['seat', 'power', 'presence', 'work', 'refusals', 'folders'],
  desktop: ['seat', 'desktopOnly.presence', 'work', 'refusals', 'folders'],
};
/**
 * What only the server keeps. Where only Claude Desktop is reported, Claude Code is signed in to
 * another account, so its plan and version are not among it.
 */
const KEPT: Record<MonitoredScope, readonly Reported[]> = {
  account: ['usage', 'plan', 'versions'],
  desktop: ['usage', 'desktopOnly.versions'],
};

/**
 * 「團隊納管」 beside the name of an account whose Claude seat reports its use to the account
 * provider; pressing it says exactly what goes to the provider, what stays on our server and what
 * is not reported, and which plugins the provider has installed. A failed plugin turns the badge a
 * quiet amber. Where only Claude Desktop's conversations are reported it says that instead. Nothing
 * of the other agents is.
 */
export function MonitoredBadge({
  status,
}: {
  status: Pick<
    InstanceStatus,
    'monitored' | 'desktopMonitored' | 'receiverPlugins' | 'codex' | 'providers'
  >;
}) {
  const { t } = useTranslation();
  const scope = monitoredScope(status);
  if (scope === null) return null;
  const plugins = status.receiverPlugins ?? [];
  const isDesktop = scope === 'desktop';
  const title = isDesktop ? t('monitoring.desktopOnly.title') : t('monitoring.title');
  const Icon = isDesktop ? DesktopAppIcon : Building2;
  const failed = failedPlugins(plugins);
  const separator = t('common.listSeparator');
  const summary = [
    title,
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
          <Icon aria-hidden="true" className={styles.icon} />
          <span className={styles.text}>
            {isDesktop ? t('monitoring.desktopOnly.badge') : t('monitoring.badge')}
          </span>
        </Button>
      </Tooltip>
      <Popover placement="bottom start" aria-label={title} className={styles.popover}>
        <MonitoringDetails
          title={title}
          isDesktop={isDesktop}
          hasCodex={status.codex !== undefined}
          hasAgy={status.providers?.some(({ provider }) => provider === AGY) === true}
          plugins={plugins}
        />
      </Popover>
    </DialogTrigger>
  );
}

function MonitoringDetails({
  title,
  isDesktop,
  hasCodex,
  hasAgy,
  plugins,
}: {
  title: string;
  isDesktop: boolean;
  hasCodex: boolean;
  hasAgy: boolean;
  plugins: readonly ReceiverPluginStatus[];
}) {
  const { t } = useTranslation();
  const Icon = isDesktop ? DesktopAppIcon : Building2;
  const scope = isDesktop ? 'desktop' : 'account';
  return (
    <div className={styles.details}>
      <header className={styles.heading}>
        <span className={styles.glyph} aria-hidden="true">
          <Icon className={styles.glyphIcon} />
        </span>
        <div className={styles.headingText}>
          <h2 className={styles.title}>{title}</h2>
          <p className={styles.lead}>
            {isDesktop ? t('monitoring.desktopOnly.managedBy') : t('monitoring.managedBy')}
          </p>
        </div>
      </header>
      <ReportedList
        label={isDesktop ? t('monitoring.desktopOnly.reported') : t('monitoring.reported')}
        items={PASSED_ON[scope]}
      />
      <ReportedList label={t('monitoring.kept')} items={KEPT[scope]} />
      <p className={styles.private}>
        <EyeOff aria-hidden="true" className={styles.privateIcon} />
        <span>
          {isDesktop ? t('monitoring.desktopOnly.notReported') : t('monitoring.notReported')}
        </span>
      </p>
      {!isDesktop && (
        <p className={styles.note}>
          <DesktopAppIcon aria-hidden="true" className={styles.privateIcon} />
          <span>{t('monitoring.desktopApp')}</span>
        </p>
      )}
      {hasCodex && (
        <p className={styles.note}>
          <ProviderIcon provider="codex" className={styles.privateIcon} />
          <span>{t('monitoring.codex')}</span>
        </p>
      )}
      {hasAgy && (
        <p className={styles.note}>
          <ProviderIcon provider={AGY} className={styles.privateIcon} />
          <span>{t('agy.account.notReported')}</span>
        </p>
      )}
      <ReceiverPlugins plugins={plugins} />
    </div>
  );
}

function ReportedList({ label, items }: { label: string; items: readonly Reported[] }) {
  const { t } = useTranslation();
  const labelId = useId();
  return (
    <section className={styles.reported} aria-labelledby={labelId}>
      <h3 id={labelId} className={styles.listLabel}>
        {label}
      </h3>
      <ul className={styles.list}>
        {items.map((key) => {
          const Icon = ICONS[key];
          return (
            <li key={key} className={styles.item}>
              <Icon aria-hidden="true" className={styles.itemIcon} />
              <span>{t(`monitoring.${key}`)}</span>
            </li>
          );
        })}
      </ul>
    </section>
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
