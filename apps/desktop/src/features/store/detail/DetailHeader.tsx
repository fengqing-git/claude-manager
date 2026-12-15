import { ChevronLeft } from 'lucide-react';
import type { ReactNode } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { DeveloperBadge } from '../badges';
import { PluginIcon } from '../parts/PluginIcon';
import styles from './DetailHeader.module.css';
import type { HeroPlugin } from './PluginHero';

export interface DetailHeaderProps {
  plugin: HeroPlugin | undefined;
  /** The head has scrolled away: the plugin's name and button join the header. */
  isScrolled: boolean;
  /** The list the page was opened from. */
  backHref: string;
  action: ReactNode;
  /** The installed plugin whose own icon stands in when the store's can't be had. */
  installedIcon?: string;
}

/** A plugin page's header: back to the store, and once scrolled, the plugin itself. */
export function DetailHeader({
  plugin,
  isScrolled,
  backHref,
  action,
  installedIcon,
}: DetailHeaderProps) {
  const { t } = useTranslation();
  return (
    <header className={styles.header} data-tauri-drag-region>
      <div className={styles.lead} data-tauri-drag-region>
        <Link href={backHref} className={styles.back}>
          <ChevronLeft aria-hidden="true" />
          {t('store.title')}
        </Link>
        {plugin && (
          <div
            className={styles.mini}
            data-shown={isScrolled || undefined}
            aria-hidden="true"
            data-tauri-drag-region
          >
            <span className={styles.rule} />
            <PluginIcon
              path={plugin.icon}
              installed={installedIcon}
              name={plugin.name}
              slug={plugin.slug}
              size={28}
            />
            <span className={styles.name}>{plugin.name}</span>
            <DeveloperBadge tier={plugin.publisher.tier} />
          </div>
        )}
      </div>
      <div className={styles.actions} data-shown={isScrolled || undefined} inert={!isScrolled}>
        {action}
      </div>
    </header>
  );
}
