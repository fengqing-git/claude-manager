import { AppWindow } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import type { InstalledPlugin, InstanceView } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import styles from './InstalledRow.module.css';

const STACKED = 3;

/** What the plugin runs for (the whole app, or its accounts) and how it is doing. */
export function PluginWhere({
  plugin,
  accounts,
}: {
  plugin: InstalledPlugin;
  /** Every account, to name the ones the plugin runs for. */
  accounts: readonly InstanceView[] | undefined;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(60_000);
  const bound = plugin.accounts
    .map((id) => accounts?.find((view) => view.instance.id === id))
    .filter((view): view is InstanceView => view !== undefined);

  const status = plugin.blocked
    ? t('plugins.status.blocked')
    : !plugin.enabled
      ? t('plugins.status.off')
      : plugin.state === 'starting'
        ? t('plugins.status.starting')
        : plugin.state === 'failed'
          ? t('plugins.status.failed')
          : t('plugins.status.updated', { time: format.relative(plugin.updatedAt, now) });
  const sub =
    plugin.kind === 'account' && bound.length > 0
      ? `${format.list(bound.map((view) => view.instance.name))} · ${status}`
      : status;

  return (
    <div className={styles.where}>
      {plugin.kind === 'app' ? (
        <p className={styles.whereTop}>
          <AppWindow aria-hidden="true" />
          {t('plugins.where.app')}
        </p>
      ) : (
        <p className={styles.whereTop}>
          {bound.length > 0 && (
            <span className={styles.stack}>
              {bound.slice(0, STACKED).map((view) => (
                <AccountAvatar
                  key={view.instance.id}
                  instance={view.instance}
                  size="tiny"
                  className={styles.stacked}
                />
              ))}
            </span>
          )}
          {t('plugins.where.accounts', { count: plugin.accounts.length })}
        </p>
      )}
      <p className={styles.whereSub} title={sub}>
        {sub}
      </p>
    </div>
  );
}
