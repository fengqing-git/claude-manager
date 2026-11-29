import { type CSSProperties, useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { isWindows } from '@/lib/platform';
import styles from './RenameField.module.css';

export interface RenameFieldProps {
  /** The row being renamed; the field lies over its title. */
  row: HTMLElement;
  /** Its title as shown, which the field starts with. */
  current: string;
  /** What it goes by without the person's title. */
  automatic: string;
  onCommit(title: string | null): void;
  onCancel(): void;
}

/** How far the field reaches before the title, which its padding gives back. */
const FIELD_INSET = 4;

/** Where the row's title starts and ends, against the list's panel. */
function measure(row: HTMLElement): CSSProperties | null {
  const panel = row.closest<HTMLElement>('nav');
  const title = row.querySelector<HTMLElement>('[data-row-title]');
  if (!panel || !title) return null;
  const box = panel.getBoundingClientRect();
  const line = row.getBoundingClientRect();
  const start = title.getBoundingClientRect().left;
  // The text stays where the title was: the field's padding makes up for its inset.
  return {
    top: line.top - box.top + 4,
    left: start - box.left - FIELD_INSET,
    width: line.right - start - 2,
    height: line.height - 8,
  };
}

/**
 * Renames a conversation in place, as Finder renames a file: the title becomes a field over the
 * row. Return saves, Escape gives up, leaving the field saves; an empty field goes back to the
 * automatic title. The field lives outside the list, whose keys would otherwise move its rows.
 */
export function RenameField({ row, current, automatic, onCommit, onCancel }: RenameFieldProps) {
  const { t } = useTranslation();
  const input = useRef<HTMLInputElement>(null);
  const isDone = useRef(false);
  const [place, setPlace] = useState<CSSProperties | null>(() => measure(row));

  useLayoutEffect(() => {
    const field = input.current;
    field?.focus();
    field?.select();
    const follow = () => setPlace(measure(row));
    const list = row.closest('[role="treegrid"]');
    list?.addEventListener('scroll', follow, { passive: true });
    window.addEventListener('resize', follow);
    const observer = new ResizeObserver(follow);
    observer.observe(row);
    return () => {
      list?.removeEventListener('scroll', follow);
      window.removeEventListener('resize', follow);
      observer.disconnect();
    };
  }, [row]);

  const finish = (save: boolean) => {
    if (isDone.current) return;
    isDone.current = true;
    const value = input.current?.value.replace(/\s+/g, ' ').trim() ?? '';
    if (!save || value === current) onCancel();
    else onCommit(value === '' || value === automatic ? null : value);
  };

  if (!place) return null;
  return (
    <input
      ref={input}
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
      onBlur={() => finish(true)}
    />
  );
}
