import type { Ref } from 'react';
import { useTranslation } from 'react-i18next';
import styles from './SuggestionGhost.module.css';

/** Whether the line drawn in `element` ends in an ellipsis: part of the suggestion is not shown. */
export function isCut(element: HTMLElement | null): boolean {
  return element !== null && element.scrollWidth > element.clientWidth;
}

/**
 * The suggested prompt, dim, where typing would start, with the key that takes it. It lies over
 * the empty field and lets every click through; the field names `hintId` for screen readers.
 * `ref` is the line of text, for `isCut`.
 */
export function SuggestionGhost({
  text,
  hintId,
  ref,
}: {
  text: string;
  hintId: string;
  ref?: Ref<HTMLSpanElement>;
}) {
  const { t } = useTranslation();
  return (
    <>
      <div className={styles.ghost} aria-hidden="true">
        <span ref={ref} className={styles.text}>
          {text}
        </span>
        <kbd className={styles.key}>{t('chat.suggestion.key')}</kbd>
      </div>
      <span id={hintId} className="visually-hidden">
        {t('chat.suggestion.hint', { text })}
      </span>
    </>
  );
}
