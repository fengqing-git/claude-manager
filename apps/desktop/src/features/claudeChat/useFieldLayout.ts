import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from 'react';

/** The row the field shares with the controls beside it: a `data-field-row` around it, else its parent. */
function rowOf(element: HTMLElement): HTMLElement | null {
  return element.closest<HTMLElement>('[data-field-row]') ?? element.parentElement;
}

/** Whether the field's text, kept to `width`, stays on one line. */
function fitsOneLine(element: HTMLTextAreaElement, width: number, line: number): boolean {
  if (width <= 0) return true;
  const saved = element.style.maxWidth;
  element.style.maxWidth = `${width}px`;
  const fits = element.scrollHeight <= line + 1;
  element.style.maxWidth = saved;
  return fits;
}

/** The width of the field's row, which the window and the panels beside the chat change. */
function useRowWidth(field: RefObject<HTMLTextAreaElement | null>): number {
  const [width, setWidth] = useState(0);
  useEffect(() => {
    const row = field.current ? rowOf(field.current) : null;
    if (!row || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry) setWidth(Math.round(entry.contentRect.width));
    });
    observer.observe(row);
    return () => observer.disconnect();
  }, [field]);
  return width;
}

/**
 * The message box's field grows with its text, up to the stylesheet's cap. While the text fits
 * one line it sits between ＋ and Send; past that it takes the box's whole width, the two under
 * it, until it would fit beside them again. True while it takes the whole width.
 */
export function useFieldLayout(field: RefObject<HTMLTextAreaElement | null>, text: string) {
  const [isTall, setIsTall] = useState(false);
  // What ＋ and Send take from the row beside the field, measured as the text outgrew it.
  const reserved = useRef(0);
  const rowWidth = useRowWidth(field);

  // biome-ignore lint/correctness/useExhaustiveDependencies: measured again whenever the text or the room for it changes.
  useLayoutEffect(() => {
    const element = field.current;
    if (!element) return;
    const shared = rowOf(element);
    // Never lower while the field is measured: with room for all of it, even for that instant, the
    // conversation above would jump to its top.
    if (shared) shared.style.minHeight = `${shared.offsetHeight}px`;
    element.style.height = 'auto';
    const row = shared?.clientWidth ?? 0;
    const line = Number.parseFloat(getComputedStyle(element).minHeight);
    const isMeasurable = line > 0 && element.clientWidth > 0;
    if (!isTall && isMeasurable && text !== '' && element.scrollHeight > line + 1) {
      reserved.current = row - element.clientWidth;
      setIsTall(true);
    } else if (
      isTall &&
      (text === '' || !isMeasurable || fitsOneLine(element, row - reserved.current, line))
    ) {
      setIsTall(false);
    }
    element.style.height = `${element.scrollHeight}px`;
    if (shared) shared.style.minHeight = '';
  }, [field, text, isTall, rowWidth]);

  return isTall;
}
