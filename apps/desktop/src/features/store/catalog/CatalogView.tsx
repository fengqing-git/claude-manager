import { RotateCw } from 'lucide-react';
import { useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { EndsSessionDialog } from '@/features/plugins/installed';
import type { StoreCatalogSort } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Spinner } from '@/ui/Spinner';
import { type useCatalog, useIsStoreEmpty } from '../data/useCatalog';
import { InstallSheet } from '../install/InstallSheet';
import { usePluginActions } from '../parts/usePluginActions';
import type { StoreCategory } from '../types';
import { CatalogSkeleton, EmptyStore, LoadFailed, NoResults } from './CatalogStates';
import styles from './CatalogView.module.css';
import { CategoryFilter } from './CategoryFilter';
import { FeaturedShelf } from './FeaturedShelf';
import { PluginCard } from './PluginCard';
import { SortMenu } from './SortMenu';
import { useLoadMore } from './useLoadMore';

const HEADINGS = {
  popular: 'store.list.popular',
  new: 'store.list.newest',
  rating: 'store.list.topRated',
} as const satisfies Record<StoreCatalogSort, string>;

export interface CatalogViewProps {
  catalog: ReturnType<typeof useCatalog>;
  /** The search as sent, after typing settles. */
  q: string;
  category: StoreCategory | null;
  sort: StoreCatalogSort;
  onCategory: (category: StoreCategory | null) => void;
  onSort: (sort: StoreCatalogSort) => void;
  onClearSearch: () => void;
}

/**
 * 探索: categories, the featured shelf, and every plugin in the order chosen, a page at a time
 * as it scrolls.
 */
export function CatalogView({
  catalog,
  q,
  category,
  sort,
  onCategory,
  onSort,
  onClearSearch,
}: CatalogViewProps) {
  const { t } = useTranslation();
  const titleId = useId();
  const actions = usePluginActions();
  const sentinel = useRef<HTMLDivElement>(null);
  const canLoad =
    catalog.hasNextPage && !catalog.isFetchingNextPage && catalog.nextPageError === null;
  useLoadMore(sentinel, canLoad, () => void catalog.fetchNextPage());
  const isFiltered = q !== '' || category !== null;
  const isStoreEmpty = useIsStoreEmpty(catalog, sort);

  const body = (() => {
    if (catalog.isPending) return <CatalogSkeleton />;
    if (catalog.isError)
      return <LoadFailed error={catalog.error} onRetry={() => void catalog.refetch()} />;
    if (catalog.items.length === 0) {
      if (isStoreEmpty) return <EmptyStore />;
      // The search or category just left had nothing; the whole list is still on its way.
      if (!isFiltered) return <CatalogSkeleton />;
      return <NoResults query={q} onClear={() => (q ? onClearSearch() : onCategory(null))} />;
    }
    return (
      <>
        {!isFiltered && (
          <FeaturedShelf
            items={catalog.featured}
            stateOf={actions.stateOf}
            progressOf={actions.progressOf}
            onGet={actions.get}
            onUpdate={actions.update}
            onStop={actions.stop}
          />
        )}
        <section className={styles.section} aria-labelledby={titleId}>
          <div className={styles.header}>
            <h2 id={titleId} className={styles.heading}>
              {q
                ? t('store.list.results')
                : category
                  ? t(`store.categories.${category}`)
                  : t(HEADINGS[sort])}
            </h2>
            {isFiltered && (
              <span className={styles.meta}>{t('store.list.count', { count: catalog.total })}</span>
            )}
            <SortMenu value={sort} onChange={onSort} />
          </div>
          <ul
            className={styles.grid}
            aria-busy={catalog.isPlaceholder || undefined}
            data-store-results
          >
            {catalog.items.map((item) => (
              <li key={item.slug} className={styles.cell}>
                <PluginCard
                  item={item}
                  state={actions.stateOf(item)}
                  progress={actions.progressOf(item)}
                  block={actions.blockOf(item)}
                  onGet={actions.get}
                  onUpdate={actions.update}
                  onStop={actions.stop}
                />
              </li>
            ))}
          </ul>
          <div ref={sentinel} className={styles.sentinel} />
          {catalog.isFetchingNextPage && (
            <div className={styles.more}>
              <Spinner label={t('store.list.loadingMore')} />
            </div>
          )}
          {catalog.nextPageError !== null && (
            <div className={styles.more}>
              <span>{t('store.list.moreFailed')}</span>
              <Button size="small" icon={<RotateCw />} onPress={() => void catalog.fetchNextPage()}>
                {t('common.retry')}
              </Button>
            </div>
          )}
        </section>
      </>
    );
  })();

  return (
    <div className={styles.view}>
      {!isStoreEmpty && <CategoryFilter value={category} onChange={onCategory} />}
      {body}
      {actions.panel && (
        <InstallSheet
          slug={actions.panel.slug}
          name={actions.panel.name}
          icon={actions.panel.icon}
          isOpen
          onOpenChange={(isOpen) => !isOpen && actions.closePanel()}
        />
      )}
      <EndsSessionDialog {...actions.updateDialog} />
    </div>
  );
}
