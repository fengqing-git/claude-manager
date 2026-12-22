import { type CSSProperties, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { isWindows } from '@/lib/platform';
import { CONVERSATION_FIELD_ATTRIBUTE } from './listFocus';
import styles from './RenameField.module.css';

export interface RenameFieldProps {
  /** The row being renamed; the field lies over its title. */
  row: HTMLElement;
  /** Its title as shown, which the field starts with. */
  current: string;
  /** What it goes by without the person's title. */
  automatic: string;
  /** `hasLeft`: the person went on to something else, which has the keyboard now. */
  onCommit(title: string | null, hasLeft: boolean): void;
  onCancel(hasLeft: boolean): void;
}

/** How far the field reaches before the title, which its padding gives back. */
const FIELD_INSET = 4;

/** The layer around the list, which scrolls it. */
function scrollerOf(row: HTMLElement): HTMLElement | null {
  return row.closest('[role="treegrid"]')?.parentElement ?? null;
}

/** Where the row's title starts and ends, in what scrolls. */
function measure(row: HTMLElement): CSSProperties | null {
  const scroller = scrollerOf(row);
  const title = row.querySelector<HTMLElement>('[data-row-title]');
  if (!scroller || !title) return null;
  const box = scroller.getBoundingClientRect();
  const line = row.getBoundingClientRect();
  const start = title.getBoundingClientRect().left;
  // The text stays where the title was: the field's padding makes up for its inset.
  return {
    top: line.top - box.top + scroller.scrollTop + 4,
    left: start - box.left - FIELD_INSET,
    width: line.right - start - 2,
    height: line.height - 8,
  };
}

/**
 * Renames a conversation in place, as Finder renames a file: the title becomes a field over the
 * row. Return saves, Escape gives up, leaving the field saves; an empty field goes back to the
 * automatic title. The field lies beside the list, so it scrolls along with its row, but not in
 * it, where the list's keys would move the rows.
 */
export function RenameField({ row, current, automatic, onCommit, onCancel }: RenameFieldProps) {
  const { t } = useTranslation();
  const input = useRef<HTMLInputElement>(null);
  const isDone = useRef(false);
  const [scroller] = useState(() => scrollerOf(row));
  const [place, setPlace] = useState<CSSProperties | null>(() => measure(row));

  useLayoutEffect(() => {
    const field = input.current;
    field?.focus();
    field?.select();
    if (!scroller) return;
    const follow = () => {
      const next = measure(row);
      // A row taken out of the list leaves the field, and what was typed, where they were.
      if (next) setPlace(next);
    };
    const sizes = new ResizeObserver(follow);
    sizes.observe(row);
    // Rows that come, go or change places shift this one. Put back in, a row plays its entrance
    // again, and is in its place once that ends.
    const moves = new MutationObserver(follow);
    moves.observe(scroller, { childList: true, subtree: true });
    scroller.addEventListener('animationend', follow);
    return () => {
      sizes.disconnect();
      moves.disconnect();
      scroller.removeEventListener('animationend', follow);
    };
  }, [row, scroller]);

  const finish = (save: boolean, hasLeft = false) => {
    if (isDone.current) return;
    isDone.current = true;
    const value = input.current?.value.replace(/\s+/g, ' ').trim() ?? '';
    if (!save || value === current) onCancel(hasLeft);
    else onCommit(value === '' || value === automatic ? null : value, hasLeft);
  };

  if (!scroller || !place) return null;
  return createPortal(
    <input
      ref={input}
      {...{ [CONVERSATION_FIELD_ATTRIBUTE]: '' }}
      className={styles.field}
      style={place}
      defaultValue={current}
      placeholder={automatic}
      maxLength={200}
      aria-label={t('tabs.rename.label')}
      title={t(isWindows() ? 'tabs.rename.windows.hint' : 'tabs.rename.hint')}
      spellCheck={false}
      autoComplete="off"
      onKeyDown={(event) => {
        event.stopPropagation();
        // WebKit tells the Enter that confirms a candidate by its keyCode alone.
        if (isComposing(event)) return;
        if (event.key === 'Enter') {
          event.preventDefault();
          finish(true);
        } else if (event.key === 'Escape') {
          event.preventDefault();
          finish(false);
        }
      }}
      // Blurred by its window going behind another, it is still the active element.
      onBlur={(event) => finish(true, document.activeElement !== event.currentTarget)}
    />,
    scroller,
  );
}
