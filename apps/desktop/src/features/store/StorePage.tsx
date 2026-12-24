import { useNavigate, useSearch } from '@tanstack/react-router';
import { Info } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useOpenPlugin } from '@/features/plugins/frame/openPlugin';
import { InstalledPlugins, useInstalledSummary } from '@/features/plugins/installed';
import { useIsStoreClosed } from '@/features/plugins/useIsStoreClosed';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { apiError } from '@/ipc/errors';
import { useDebounced } from '@/lib/useDebounced';
import { PageHeader } from '@/ui/PageHeader';
import { PageLayout } from '@/ui/PageLayout';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { Spinner } from '@/ui/Spinner';
import { CatalogSearch } from './catalog/CatalogSearch';
import { CatalogView } from './catalog/CatalogView';
import { setCatalogSort, useCatalogSort } from './data/catalogSort';
import { useInstallProgressFeed } from './data/installProgress';
import { useCatalog } from './data/useCatalog';
import { useStoreStatus } from './data/useStoreStatus';
import { StoreGate } from './StoreGate';
import styles from './StorePage.module.css';
import {
  parseStoreSearch,
  rememberStoreSearch,
  type StoreSearch,
  type StoreTab,
  storeSearchInput,
} from './storeSearch';

function TabLabel({ tab, updates }: { tab: StoreTab; updates: number }) {
  const { t } = useTranslation();
  if (tab === 'explore') return t('store.tabs.explore');
  return (
    <span className={styles.tabLabel}>
      {t('store.tabs.installed')}
      {updates > 0 && (
        <>
          <span className={styles.badge} aria-hidden="true">
            {updates}
          </span>
          <span className="visually-hidden">{t('store.tabs.updates', { count: updates })}</span>
        </>
      )}
    </span>
  );
}

function StoreContent() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const openPlugin = useOpenPlugin();
  const search = parseStoreSearch(useSearch({ strict: false }) as Record<string, unknown>);
  rememberStoreSearch(search);
  const q = useDebounced(search.q.trim(), 220);
  const sort = useCatalogSort();
  const catalog = useCatalog({ q, category: search.category, sort });
  const summary = useInstalledSummary();
  useInstallProgressFeed();
  const go = (patch: Partial<StoreSearch>) =>
    void navigate({
      to: '/store',
      search: storeSearchInput({ ...search, ...patch }),
      replace: true,
    });
  const isInstalledTab = search.tab === 'installed';
  const isFiltered = isInstalledTab ? search.q.trim() !== '' : q !== '' || search.category !== null;
  // A search or a category counts its results beside its own heading instead.
  let meta: string | undefined;
  if (isFiltered) meta = undefined;
  else if (isInstalledTab)
    meta = summary && t('store.list.installed', { count: summary.installed });
  else if (catalog.items.length > 0) meta = t('store.list.plugins', { count: catalog.total });

  return (
    <PageLayout
      header={
        <PageHeader
          className={styles.storeHeader}
          title={t('store.title')}
          meta={meta}
          actions={
            <div className={styles.actions}>
              <CatalogSearch
                value={search.q}
                onChange={(value) => go({ q: value })}
                onSubmit={() =>
                  document.querySelector<HTMLElement>('[data-store-results] a')?.focus()
                }
              />
              <SegmentedControl
                aria-label={t('store.title')}
                segments={(['explore', 'installed'] as const).map((tab) => ({
                  id: tab,
                  label: <TabLabel tab={tab} updates={summary?.updates ?? 0} />,
                }))}
                value={search.tab}
                onChange={(tab) => go({ tab })}
              />
            </div>
          }
        />
      }
    >
      {isInstalledTab ? (
        <InstalledPlugins
          query={search.q}
          onOpenPlugin={openPlugin}
          onShowPlugin={(slug) => void navigate({ to: '/store/$slug', params: { slug } })}
          onBrowse={() => go({ tab: 'explore', q: '', category: null })}
        />
      ) : (
        <CatalogView
          catalog={catalog}
          q={q}
          category={search.category}
          sort={sort}
          onCategory={(category) => go({ category })}
          onSort={setCatalogSort}
          onClearSearch={() => go({ q: '' })}
        />
      )}
    </PageLayout>
  );
}

/**
 * Closed to this member, or not known to be open, as right after signing in or when asking is
 * refused: the plugins installed here, and why only those.
 */
function ClosedStore() {
  const { t } = useTranslation();
  const { refusal } = useStoreStatus();
  const isClosed = useIsStoreClosed();
  const summary = useInstalledSummary();
  const openPlugin = useOpenPlugin();
  const problem = isClosed ? apiError('store_closed', 'the store is closed') : refusal;
  const meta = summary && t('store.list.installed', { count: summary.installed });
  return (
    <PageLayout header={<PageHeader title={t('store.title')} meta={meta} />}>
      <div className={styles.closed}>
        <p className={styles.closedNote}>
          {problem ? <Info aria-hidden="true" /> : <Spinner size="small" />}
          {problem ? describeError(problem, currentLanguage()).title : t('common.loading')}
        </p>
        <InstalledPlugins onOpenPlugin={openPlugin} />
      </div>
    </PageLayout>
  );
}

function StoreBody() {
  const { open } = useStoreStatus();
  return open ? <StoreContent /> : <ClosedStore />;
}

/** 應用商店: find plugins, see what each does, and get them with one press. */
export function StorePage() {
  return (
    <StoreGate>
      <StoreBody />
    </StoreGate>
  );
}
