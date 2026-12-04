import { Globe } from 'lucide-react';
import type { MouseEvent, ReactNode } from 'react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { ICON_XS } from '../kit/icons';
import type { ToolDetail } from '../toolDetail';
import styles from './WebSources.module.css';
import { hostOf, openableUrl } from './webLinks';

type FetchDetail = Extract<ToolDetail, { kind: 'fetch' }>;

/**
 * A web page's address that opens in the person's browser, or with the team browser in the
 * account's own; any other address stays text.
 */
function PageLink({
  url,
  className,
  children,
}: {
  url: string;
  className: string | undefined;
  children: ReactNode;
}) {
  const openWebLink = useOpenWebLink();
  const openable = openableUrl(url);
  if (!openable) return <span className={className}>{children}</span>;
  return (
    <a
      className={className}
      href={openable}
      title={openable}
      onClick={(event: MouseEvent) => {
        event.preventDefault();
        openWebLink(openable);
      }}
    >
      {children}
    </a>
  );
}

/** Where a web search looked: each page by its title and its site. */
export function WebSources({ sources }: { sources: readonly { title: string; url: string }[] }) {
  const { t } = useTranslation();
  const label = useId();
  if (sources.length === 0) return null;
  return (
    <div className={styles.sources}>
      <p id={label} className={styles.label}>
        {t('chat.toolView.sources')}
      </p>
      <ul className={styles.list} aria-labelledby={label}>
        {sources.map((source, index) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: one fixed list; a page may come twice.
          <li key={index}>
            <PageLink url={source.url} className={styles.source}>
              <Globe {...ICON_XS} className={styles.icon} />
              <span className={styles.title}>{source.title.trim() || hostOf(source.url)}</span>
              <span className={styles.host}>{hostOf(source.url)}</span>
            </PageLink>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** The page a fetch read: its site and how the server answered, then its address. */
export function FetchedPage({ detail }: { detail: FetchDetail }) {
  const { t } = useTranslation();
  const site = hostOf(detail.url);
  return (
    <div className={styles.fetched}>
      <p className={styles.site}>
        <Globe {...ICON_XS} className={styles.icon} />
        <span>
          {detail.code === null
            ? site
            : t('chat.toolView.fetched', { host: site, code: detail.code })}
        </span>
      </p>
      <PageLink url={detail.url} className={styles.address}>
        <bdi>{detail.url}</bdi>
      </PageLink>
    </div>
  );
}
