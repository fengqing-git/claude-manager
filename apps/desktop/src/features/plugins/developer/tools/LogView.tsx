import { ArrowDown, ChevronUp, Copy, Eraser, Search, TriangleAlert, X } from 'lucide-react';
import { memo, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Button as AriaButton, Input, SearchField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { toLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { ToggleChip } from '@/ui/Chip';
import { InlineError } from '@/ui/InlineError';
import { Spinner } from '@/ui/Spinner';
import { showToast } from '@/ui/Toast';
import { preciseTime } from './devClock';
import styles from './LogView.module.css';
import {
  asText,
  type BookLine,
  finderOf,
  isFiltered,
  LEVELS,
  type LogFilter,
  NO_FILTER,
  partsOf,
  withLevel,
} from './logLines';
import type { DevLogsFeed } from './useDevLogs';

/** Lines drawn at once; 「顯示更早的記錄」 adds as many again above them. */
const PAGE = 500;
/** Closer to the end than this, the view keeps up with new lines. */
const NEAR_END = 24;

interface Place {
  /** What the place was taken in: a cleared screen or another search starts at the end again. */
  key: string;
  /** The first line drawn, once the view no longer slides along with the newest lines. */
  from: number | null;
  /** Scrolled up from the end, reading. */
  isAway: boolean;
}

const AT_END = { from: null, isAway: false } as const;

const LogLine = memo(function LogLine({
  line,
  finder,
  locale,
  gap,
}: {
  line: BookLine;
  finder: RegExp | null;
  locale: string;
  gap: string;
}) {
  return (
    <>
      {line.gapBefore && <span className={styles.gap}>{gap}</span>}
      <span className={styles.line} data-level={line.level}>
        <span className={styles.time}>{preciseTime(line.at, locale)}</span>{' '}
        <span className={styles.level}>{line.level.toUpperCase()}</span>{' '}
        <span className={styles.message}>
          {finder
            ? partsOf(line.message, finder).map((part) =>
                part.isFound ? <mark key={part.at}>{part.text}</mark> : part.text,
              )
            : line.message}
        </span>
      </span>
    </>
  );
});

export interface LogViewProps {
  feed: DevLogsFeed;
  filter: LogFilter;
  onFilterChange: (filter: LogFilter) => void;
  /** The lines the filter keeps, oldest first. */
  matching: readonly BookLine[];
}

/**
 * A plugin's log as it is written, the newest line at the bottom: searchable, filtered by level,
 * and always plain text. Scrolled up, it holds still for reading until 「跳到最新」.
 */
export function LogView({ feed, filter, onFilterChange, matching }: LogViewProps) {
  const { t, i18n } = useTranslation();
  const { locale } = useFormat();
  const scroller = useRef<HTMLDivElement>(null);
  // How far from the end to stay while earlier lines are added above.
  const keptFromEnd = useRef<number | null>(null);
  const { book, error } = feed;
  const placeKey = `${book?.generation ?? 0}\n${filter.text}\n${[...filter.levels].join()}`;
  const [place, setPlace] = useState<Place>({ key: placeKey, ...AT_END });
  const { from, isAway } = place.key === placeKey ? place : AT_END;
  const shown = useMemo(() => {
    if (from === null) return matching.slice(-PAGE);
    const start = matching.findIndex((line) => line.seq >= from);
    return start < 0 ? [] : matching.slice(start);
  }, [matching, from]);
  const finder = useMemo(() => finderOf(filter.text), [filter.text]);

  useLayoutEffect(() => {
    const box = scroller.current;
    if (!box || shown.length === 0) return;
    if (keptFromEnd.current !== null) {
      box.scrollTop = box.scrollHeight - keptFromEnd.current;
      keptFromEnd.current = null;
    } else if (!isAway) {
      box.scrollTop = box.scrollHeight;
    }
  }, [shown, isAway]);

  if (error && !book) {
    return (
      <InlineError
        title={t('devTools.logs.failed')}
        hint={describeError(toApiError(error), toLanguage(i18n.language)).title}
        actions={
          <Button size="small" onPress={feed.retry}>
            {t('common.retry')}
          </Button>
        }
      />
    );
  }

  const onScroll = () => {
    const box = scroller.current;
    if (!box) return;
    const away = box.scrollHeight - box.scrollTop - box.clientHeight > NEAR_END;
    if (away === isAway) return;
    // Reading from here on: the lines drawn stay put while new ones arrive below.
    const top = from ?? shown[0]?.seq ?? null;
    setPlace({ key: placeKey, isAway: away, from: away ? top : null });
  };

  const showEarlier = () => {
    const box = scroller.current;
    if (box) keptFromEnd.current = box.scrollHeight - box.scrollTop;
    const first = matching[Math.max(0, matching.length - shown.length - PAGE)];
    if (first) setPlace({ key: placeKey, isAway, from: first.seq });
  };

  const toLatest = () => {
    setPlace({ key: placeKey, ...AT_END });
    scroller.current?.focus({ preventScroll: true });
  };

  const gap = t('devTools.logs.gap');
  const count = !book
    ? null
    : isFiltered(filter)
      ? t('devTools.logs.matching', { count: matching.length, total: book.lines.length })
      : t('devTools.logs.count', { count: book.lines.length });

  const placeholder = !book ? (
    <Spinner label={t('devTools.logs.loading')} />
  ) : book.lines.length === 0 ? (
    <p>{t(book.isCleared ? 'devTools.logs.cleared' : 'devTools.logs.empty')}</p>
  ) : (
    <>
      <p>{t('devTools.logs.noMatch')}</p>
      <Button size="small" onPress={() => onFilterChange(NO_FILTER)}>
        {t('devTools.logs.showAll')}
      </Button>
    </>
  );

  return (
    <>
      <div className={styles.toolbar}>
        <SearchField
          className={styles.search}
          aria-label={t('devTools.logs.search')}
          value={filter.text}
          onChange={(text) => onFilterChange({ ...filter, text })}
        >
          <Search className={styles.searchIcon} aria-hidden="true" />
          <Input className={styles.searchInput} placeholder={t('devTools.logs.search')} />
          {filter.text && (
            <AriaButton className={styles.searchClear} aria-label={t('devTools.logs.clearSearch')}>
              <X aria-hidden="true" />
            </AriaButton>
          )}
        </SearchField>
        {/* biome-ignore lint/a11y/useSemanticElements: a fieldset holds form fields; these are buttons. */}
        <div className={styles.levels} role="group" aria-label={t('devTools.logs.levels')}>
          {LEVELS.map((level) => (
            <ToggleChip
              key={level}
              isSelected={filter.levels.has(level)}
              onChange={(isShown) =>
                onFilterChange({ ...filter, levels: withLevel(filter.levels, level, isShown) })
              }
              leading={<span className={styles.dot} data-level={level} aria-hidden="true" />}
            >
              {t(`devTools.logs.level.${level}`)}
            </ToggleChip>
          ))}
        </div>
      </div>
      <div className={styles.frame}>
        <div
          ref={scroller}
          className={styles.log}
          role="log"
          aria-live="off"
          aria-label={t('devTools.logs.label')}
          // biome-ignore lint/a11y/noNoninteractiveTabindex: it scrolls, so the keyboard must reach it.
          tabIndex={0}
          onScroll={onScroll}
        >
          {shown.length < matching.length && (
            <div className={styles.earlier}>
              <Button size="small" variant="plain" icon={<ChevronUp />} onPress={showEarlier}>
                {t('devTools.logs.earlier')}
              </Button>
            </div>
          )}
          {shown.length > 0 ? (
            <pre className={styles.lines}>
              {shown.map((line) => (
                <LogLine key={line.seq} line={line} finder={finder} locale={locale} gap={gap} />
              ))}
            </pre>
          ) : (
            <div className={styles.placeholder}>{placeholder}</div>
          )}
        </div>
        {isAway && shown.length > 0 && (
          <Button size="small" icon={<ArrowDown />} className={styles.latest} onPress={toLatest}>
            {t('devTools.logs.latest')}
          </Button>
        )}
      </div>
      <div className={styles.status}>
        <span>{count}</span>
        <span className={styles.stale} role="status">
          {error && book && (
            <>
              <TriangleAlert aria-hidden="true" />
              {t('devTools.logs.stale')}
            </>
          )}
        </span>
      </div>
    </>
  );
}

/** The log's buttons in the sheet's footer: clear the screen, copy what it shows as text. */
export function LogActions({
  feed,
  matching,
}: {
  feed: DevLogsFeed;
  matching: readonly BookLine[];
}) {
  const { t } = useTranslation();
  const host = useHost();
  const copy = async () => {
    await host.copyText(asText(matching, t('devTools.logs.gap')));
    showToast({ title: t('devTools.logs.copied', { count: matching.length }), tone: 'success' });
  };
  return (
    <>
      <Button
        icon={<Eraser />}
        className={styles.clear}
        isDisabled={!feed.book}
        onPress={feed.clear}
      >
        {t('devTools.logs.clear')}
      </Button>
      <Button icon={<Copy />} isDisabled={matching.length === 0} onPress={() => void copy()}>
        {t('devTools.logs.copy')}
      </Button>
    </>
  );
}
