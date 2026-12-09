import { type ReactNode, useId, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { LineTone } from '../model/words';
import styles from './Handover.module.css';

const SHOWN = 5;

/** A list of the page's, the first few until more is asked for. */
export function MoreList<T>({
  items,
  keyOf,
  labelledBy,
  children,
}: {
  items: readonly T[];
  keyOf: (item: T) => string;
  /** The heading that names it, where its section's does not. */
  labelledBy?: string;
  children: (item: T) => ReactNode;
}) {
  const { t } = useTranslation();
  const [isAll, setAll] = useState(false);
  const listId = useId();
  const more = items.length - SHOWN;
  const shown = isAll ? items : items.slice(0, SHOWN);
  return (
    <>
      <ul id={listId} className={styles.list} aria-labelledby={labelledBy}>
        {shown.map((item) => (
          <li key={keyOf(item)}>{children(item)}</li>
        ))}
      </ul>
      {more > 0 && (
        <Button
          className={styles.more}
          aria-expanded={isAll}
          aria-controls={listId}
          onPress={() => setAll(!isAll)}
        >
          {isAll ? t('crewPanels.daily.less') : t('crewPanels.daily.more', { count: more })}
        </Button>
      )}
    </>
  );
}

/** One part of the page: its title and how many, then what it holds, or one quiet line. */
export function FactSection<T>({
  title,
  none,
  items,
  keyOf,
  isUrgent = false,
  children,
}: {
  title: string;
  /** What it says while it holds nothing. */
  none: string;
  items: readonly T[];
  keyOf: (item: T) => string;
  /** It waits for the person: its count stands out. */
  isUrgent?: boolean;
  children: (item: T) => ReactNode;
}) {
  const titleId = useId();
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <SectionTitle id={titleId} count={items.length} isUrgent={isUrgent}>
        {title}
      </SectionTitle>
      {items.length === 0 ? (
        <p className={styles.none}>{none}</p>
      ) : (
        <MoreList items={items} keyOf={keyOf}>
          {children}
        </MoreList>
      )}
    </section>
  );
}

export function SectionTitle({
  id,
  count,
  isUrgent = false,
  children,
}: {
  id: string;
  count: number;
  isUrgent?: boolean;
  children: ReactNode;
}) {
  return (
    <h3 id={id} className={styles.title}>
      {children}
      {count > 0 && (
        <span className={styles.count} data-urgent={isUrgent || undefined}>
          {count}
        </span>
      )}
    </h3>
  );
}

/**
 * A row: what it is over a quieter line, and a time or length at its end. One that opens is a
 * button, named by all of it.
 */
export function FactRow({
  main,
  sub,
  side,
  tone,
  hint,
  isMono = false,
  isWrapped = false,
  onPress,
}: {
  main: string;
  sub?: string | undefined;
  side?: string | undefined;
  /** The quieter line's tone, as a task's line reads. */
  tone?: LineTone;
  /** What a tooltip says of the quieter line. */
  hint?: string | undefined;
  isMono?: boolean;
  /** Runs to a second line before it is cut. */
  isWrapped?: boolean;
  onPress?: () => void;
}) {
  const { t } = useTranslation();
  const content = (
    <>
      <span className={styles.rowText}>
        <span
          className={styles.rowMain}
          data-mono={isMono || undefined}
          data-wrap={isWrapped || undefined}
          title={isWrapped ? undefined : main}
        >
          {main}
        </span>
        {sub && (
          <span className={styles.rowSub} data-tone={tone} title={hint ?? sub}>
            {sub}
          </span>
        )}
      </span>
      {side && <span className={styles.side}>{side}</span>}
    </>
  );
  const label = [main, sub, side].filter(Boolean).join(t('common.listSeparator'));
  return onPress ? (
    <Button className={styles.row} aria-label={label} onPress={onPress}>
      {content}
    </Button>
  ) : (
    <div className={styles.row}>{content}</div>
  );
}
