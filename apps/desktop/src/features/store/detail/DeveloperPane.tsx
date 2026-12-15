import { ArrowUpRight, Globe, LifeBuoy, LockKeyhole } from 'lucide-react';
import { type Ref, useId } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import { initialOf } from '@/ui/Avatar';
import { DeveloperBadge } from '../badges';
import { usePublisherPlugins } from '../data/usePublisherPlugins';
import { useStoreImage } from '../data/useStoreImage';
import { PluginIcon } from '../parts/PluginIcon';
import { isSecureLink } from '../parts/secureLink';
import { useStoreFormat } from '../parts/useStoreFormat';
import type { StorePluginPage } from '../types';
import { Block, Pane } from './Block';
import styles from './DeveloperPane.module.css';

const LINKS = [
  { key: 'website', Icon: Globe },
  { key: 'support', Icon: LifeBuoy },
  { key: 'privacy', Icon: LockKeyhole },
] as const;

/** Where a link goes, as people know places: `sky.example.com`. */
function hostOf(address: string): string {
  try {
    return new URL(address).hostname;
  } catch {
    return address;
  }
}

/** The developer's picture, or the first character of their name until it comes or without one. */
function PublisherMark({ name, avatar }: { name: string; avatar: string | null }) {
  const image = useStoreImage(avatar);
  return (
    <span className={styles.mark} data-picture={image.src ? true : undefined} aria-hidden="true">
      {image.src ? (
        <img className={styles.picture} src={image.src} alt="" draggable={false} />
      ) : (
        initialOf(name)
      )}
    </span>
  );
}

export interface DeveloperPaneProps {
  page: StorePluginPage;
  headingRef?: Ref<HTMLHeadingElement>;
}

/**
 * 開發者: who made it, how their plugins fare, where to find them on the web, and a few more of
 * theirs. Their links are https only and open in the browser.
 */
export function DeveloperPane({ page, headingRef }: DeveloperPaneProps) {
  const { t } = useTranslation();
  const host = useHost();
  const format = useStoreFormat();
  const titleId = useId();
  const { publisher } = page;
  const others = usePublisherPlugins(publisher.id, page.slug);
  const links = LINKS.flatMap(({ key, Icon }) => {
    const address = publisher[key];
    return address && isSecureLink(address) ? [{ key, Icon, address }] : [];
  });
  return (
    <Block title={t('store.page.developer')} headingRef={headingRef}>
      <Pane>
        <div className={styles.card}>
          <PublisherMark name={publisher.name} avatar={publisher.avatar} />
          <div className={styles.identity}>
            <div className={styles.name}>
              <span className={styles.nameText}>{publisher.name}</span>
              <DeveloperBadge tier={publisher.tier} />
            </div>
            <div className={styles.stats}>
              {publisher.average === null
                ? t('store.page.publisherPlugins', { count: publisher.plugins })
                : t('store.page.publisherStats', {
                    count: publisher.plugins,
                    average: format.average(publisher.average),
                  })}
            </div>
          </div>
        </div>
        {links.length > 0 && (
          <ul className={styles.links} aria-label={t('store.page.links.label')}>
            {links.map(({ key, Icon, address }) => {
              const label = t(`store.page.links.${key}`);
              const place = key === 'privacy' ? t('store.page.links.policy') : hostOf(address);
              return (
                <li key={key} className={styles.linkRow}>
                  <Icon className={styles.linkIcon} aria-hidden="true" />
                  <span className={styles.linkLabel} aria-hidden="true">
                    {label}
                  </span>
                  <Link
                    className={styles.link}
                    aria-label={t('store.page.links.open', { label, place })}
                    onPress={() => {
                      if (isSecureLink(address)) void host.openExternal(address);
                    }}
                  >
                    <span className={styles.linkText}>{place}</span>
                    <ArrowUpRight aria-hidden="true" />
                  </Link>
                </li>
              );
            })}
          </ul>
        )}
        {others.length > 0 && (
          <div className={styles.more}>
            <span id={titleId} className={styles.moreTitle}>
              {t('store.page.samePublisher')}
            </span>
            <ul className={styles.rows} aria-labelledby={titleId}>
              {others.map((item) => (
                <li key={item.slug} className={styles.row}>
                  <PluginIcon path={item.icon} name={item.name} slug={item.slug} size={28} />
                  <Link href={`/store/${encodeURIComponent(item.slug)}`} className={styles.rowLink}>
                    {item.name}
                  </Link>
                  <span className={styles.rowMeta}>{t(`store.badge.kind.${item.kind}`)}</span>
                </li>
              ))}
            </ul>
          </div>
        )}
      </Pane>
    </Block>
  );
}
