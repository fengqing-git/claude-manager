import { Search, X } from 'lucide-react';
import { type Ref, useEffect, useRef } from 'react';
import { Button, Radio, RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { isWindows } from '@/lib/platform';
import { IconButton } from '@/ui/IconButton';
import type { RailBy } from '../model/rail';
import styles from './RailToolbar.module.css';

const VIEWS: readonly RailBy[] = ['status', 'member'];

/**
 * How the tasks are grouped, the search over all of them in the grouping's place, and the way to
 * pick several.
 */
export function RailToolbar({
  view,
  onView,
  search,
  onSearch,
  isPicking,
  onPicking,
  canPick,
  pickRef,
}: {
  view: RailBy;
  onView: (view: RailBy) => void;
  /** What is typed; `null` while not searching. */
  search: string | null;
  onSearch: (search: string | null) => void;
  isPicking: boolean;
  onPicking: (isPicking: boolean) => void;
  /** There is an open task to pick. */
  canPick: boolean;
  /** The way in and out of picking, where the keyboard goes once picking ends. */
  pickRef: Ref<HTMLButtonElement>;
}) {
  const { t } = useTranslation();
  const field = useRef<HTMLInputElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  // The keyboard goes into the field as it opens, and back to its button as it closes.
  const wasSearching = useRef(false);
  const isSearching = search !== null;
  useEffect(() => {
    if (isSearching) field.current?.focus();
    else if (wasSearching.current) {
      const active = document.activeElement;
      if (active === null || active === document.body) opener.current?.focus();
    }
    wasSearching.current = isSearching;
  }, [isSearching]);

  return (
    <div className={styles.toolbar} data-searching={isSearching || undefined}>
      {search === null ? (
        <RadioGroup
          className={styles.views}
          aria-label={t('crewRail.view.label')}
          orientation="horizontal"
          value={view}
          onChange={(next) => onView(next as RailBy)}
        >
          {VIEWS.map((id) => (
            <Radio key={id} value={id} className={styles.view}>
              {t(`crewRail.view.${id}`)}
            </Radio>
          ))}
        </RadioGroup>
      ) : (
        <div className={styles.search}>
          <Search className={styles.searchIcon} aria-hidden="true" />
          <input
            ref={field}
            className={styles.field}
            data-rail-search=""
            type="text"
            value={search}
            placeholder={t('crew.rail.search')}
            aria-label={t('crew.rail.search')}
            spellCheck={false}
            autoComplete="off"
            onChange={(event) => onSearch(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== 'Escape' || isComposing(event)) return;
              event.preventDefault();
              event.stopPropagation();
              // The first Escape empties it, the next one puts it away.
              onSearch(search === '' ? null : '');
            }}
          />
          <Button
            className={styles.clear}
            aria-label={t('crewRail.search.close')}
            onPress={() => onSearch(null)}
          >
            <X aria-hidden="true" />
          </Button>
        </div>
      )}
      <div className={styles.tools}>
        {search === null && (
          <IconButton
            ref={opener}
            label={t('crewRail.search.open')}
            icon={<Search />}
            shortcut={isWindows() ? 'Ctrl+F' : '⌘F'}
            size="small"
            className={styles.searchOpen}
            onPress={() => onSearch('')}
          />
        )}
        {(canPick || isPicking) && (
          <Button
            ref={pickRef}
            className={styles.pick}
            data-on={isPicking || undefined}
            onPress={() => onPicking(!isPicking)}
          >
            {t(isPicking ? 'crewRail.select.done' : 'crewRail.select.start')}
          </Button>
        )}
      </div>
    </div>
  );
}
