import { Puzzle, TriangleAlert } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import type { ReceiverPluginStatus } from '@/ipc/types';
import { CopyButton } from '@/ui/CopyButton';
import { classNames } from '@/ui/classNames';
import { Spinner } from '@/ui/Spinner';
import styles from './ReceiverPlugins.module.css';

/** How many of the provider's plugins failed; any at all gives the badge a quiet warning. */
export function failedPlugins(plugins: readonly ReceiverPluginStatus[] | undefined): number {
  return plugins?.filter((plugin) => plugin.state === 'failed').length ?? 0;
}

/**
 * The plugins the account provider has installed in this account's Linux, and how each one
 * stands. Nothing at all when there are none.
 */
export function ReceiverPlugins({ plugins }: { plugins: readonly ReceiverPluginStatus[] }) {
  const { t } = useTranslation();
  const titleId = useId();
  if (plugins.length === 0) return null;
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <div className={styles.intro}>
        <h3 id={titleId} className={styles.title}>
          {t('monitoring.plugins.title')}
        </h3>
        <p className={styles.explanation}>{t('monitoring.plugins.explanation')}</p>
      </div>
      <ul className={styles.list}>
        {plugins.map((plugin) => (
          // A seat has one receiver, whose plugin names are unique.
          <PluginRow key={plugin.name} plugin={plugin} />
        ))}
      </ul>
    </section>
  );
}

function PluginRow({ plugin }: { plugin: ReceiverPluginStatus }) {
  const { t } = useTranslation();
  const host = useHost();
  const isBusy = plugin.state === 'installing' || plugin.state === 'removing';
  const detail = plugin.state === 'failed' ? plugin.detail?.trim() : undefined;
  return (
    <li className={styles.plugin} data-state={plugin.state}>
      <Puzzle aria-hidden="true" className={styles.icon} />
      <span className={styles.name} translate="no">
        {plugin.name}
      </span>
      <span className="visually-hidden">{t('common.listSeparator')}</span>
      <span className={styles.state}>
        {isBusy && <Spinner size="small" className={styles.spinner} />}
        {plugin.state === 'failed' && (
          <TriangleAlert aria-hidden="true" className={styles.stateIcon} />
        )}
        {t(`monitoring.plugins.${plugin.state}`)}
      </span>
      {detail && (
        <div className={styles.detail}>
          <section
            className={classNames(styles.output, 'selectable')}
            aria-label={t('monitoring.plugins.details', { name: plugin.name })}
            // biome-ignore lint/a11y/noNoninteractiveTabindex: it scrolls, so the keyboard must reach it.
            tabIndex={0}
          >
            {detail}
          </section>
          <CopyButton
            size="small"
            label={t('monitoring.plugins.copyDetails')}
            onCopy={() => host.copyText(detail)}
          />
        </div>
      )}
    </li>
  );
}
