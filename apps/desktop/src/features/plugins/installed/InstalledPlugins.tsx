import { Blocks } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { useDevStatus } from '@/features/plugins/developer/useDevStatus';
import { toLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import { useInstances } from '@/ipc/queries';
import type { InstalledPlugin, InstanceView, PluginKind } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { InlineError } from '@/ui/InlineError';
import { ListGroup } from '@/ui/List';
import { Spinner } from '@/ui/Spinner';
import { AutoUpdateGroup } from './AutoUpdateGroup';
import styles from './InstalledPlugins.module.css';
import { InstalledRow } from './InstalledRow';
import { RemovedGroup } from './RemovedGroup';
import { useInstalledPlugins } from './usePlugins';

export interface InstalledPluginsProps {
  /** The page's search: keeps the plugins whose name, developer or slug has it. */
  query?: string;
  /** Opens a plugin's own page; without it rows have no 「開啟」. */
  onOpenPlugin?: (plugin: InstalledPlugin) => void;
  /** Shows a plugin's page in the store. */
  onShowPlugin?: (slug: string) => void;
  /** Goes to the store's plugins, from the empty page. */
  onBrowse?: () => void;
}

function matches(plugin: { name: string; slug: string; publisher?: string | null }, query: string) {
  const needle = query.trim().toLocaleLowerCase();
  if (!needle) return true;
  return [plugin.name, plugin.slug, plugin.publisher ?? ''].some((text) =>
    text.toLocaleLowerCase().includes(needle),
  );
}

function Section({
  kind,
  plugins,
  autoUpdate,
  accounts,
  isDevMode,
  onOpenPlugin,
  onShowPlugin,
}: {
  /** `dev`: the plugins loaded from folders in developer mode, of either kind. */
  kind: PluginKind | 'dev';
  plugins: readonly InstalledPlugin[];
  autoUpdate: boolean;
  accounts: readonly InstanceView[] | undefined;
  isDevMode: boolean;
  onOpenPlugin?: (plugin: InstalledPlugin) => void;
  onShowPlugin?: (slug: string) => void;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  const motion = useListMotion(plugins, (plugin) => plugin.id);
  // Stays while its last row leaves.
  if (motion.entries.length === 0) return null;
  const description =
    kind === 'dev'
      ? t(isDevMode ? 'developer.section.description' : 'developer.section.off')
      : t(`plugins.kind.${kind}.description`);
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <header className={styles.sectionHeader}>
        <div className={styles.sectionHead}>
          <h2 id={titleId} className={styles.sectionTitle}>
            {kind === 'dev' ? t('developer.section.title') : t(`plugins.kind.${kind}.title`)}
          </h2>
          <span className={styles.sectionCount}>
            {t('plugins.kind.count', { count: plugins.length })}
          </span>
        </div>
        <p className={styles.sectionDescription}>{description}</p>
      </header>
      <ListGroup {...motion.listProps} aria-labelledby={titleId}>
        {motion.entries.map((entry) => (
          <InstalledRow
            key={entry.key}
            plugin={entry.item}
            autoUpdate={autoUpdate}
            accounts={accounts}
            isDevMode={isDevMode}
            onOpen={onOpenPlugin}
            onShow={onShowPlugin}
            motion={motion.rowProps(entry)}
          />
        ))}
      </ListGroup>
    </section>
  );
}

/**
 * The plugins installed on this computer, from its own records: shown offline too. Lays out the
 * page's content only; the store page around it holds the title, search and tabs.
 */
export function InstalledPlugins({
  query = '',
  onOpenPlugin,
  onShowPlugin,
  onBrowse,
}: InstalledPluginsProps) {
  const { t, i18n } = useTranslation();
  const list = useInstalledPlugins();
  const { data: accounts } = useInstances();
  const isDevMode = useDevStatus().data?.enabled ?? false;

  if (list.isPending) {
    return (
      <div className={styles.status}>
        <Spinner label={t('plugins.loading')} />
      </div>
    );
  }
  if (list.isError) {
    return (
      <div className={styles.page}>
        <InlineError
          title={t('plugins.loadFailed')}
          hint={describeError(toApiError(list.error), toLanguage(i18n.language)).title}
          actions={
            <Button size="small" onPress={() => void list.refetch()}>
              {t('common.retry')}
            </Button>
          }
        />
      </div>
    );
  }

  const { plugins, removed, autoUpdate, checkedAt } = list.data;
  if (plugins.length === 0 && removed.length === 0) {
    return (
      <div className={styles.page}>
        <EmptyState
          icon={<Blocks />}
          title={t('plugins.empty.title')}
          description={t('plugins.empty.description')}
          actions={
            onBrowse && (
              <Button variant="primary" onPress={onBrowse}>
                {t('plugins.empty.browse')}
              </Button>
            )
          }
        />
      </div>
    );
  }

  const shown = plugins.filter((plugin) => matches(plugin, query));
  const shownRemoved = removed.filter((plugin) => matches(plugin, query));
  const devPlugins = shown.filter((plugin) => plugin.dev !== undefined);
  const fromStore = shown.filter((plugin) => plugin.dev === undefined);
  const appPlugins = fromStore.filter((plugin) => plugin.kind === 'app');
  const accountPlugins = fromStore.filter((plugin) => plugin.kind !== 'app');
  const sectionProps = { autoUpdate, accounts, isDevMode, onOpenPlugin, onShowPlugin };

  return (
    <div className={styles.page}>
      {plugins.length > 0 && <AutoUpdateGroup isOn={autoUpdate} checkedAt={checkedAt} />}
      {shown.length === 0 && shownRemoved.length === 0 ? (
        <p className={styles.noResults} role="status">
          {t('plugins.noResults', { query: query.trim() })}
        </p>
      ) : (
        <>
          <Section kind="dev" plugins={devPlugins} {...sectionProps} />
          <Section kind="app" plugins={appPlugins} {...sectionProps} />
          <Section kind="account" plugins={accountPlugins} {...sectionProps} />
          {fromStore.length > 0 && <p className={styles.footer}>{t('plugins.uninstall.note')}</p>}
          <RemovedGroup removed={shownRemoved} />
        </>
      )}
    </div>
  );
}
