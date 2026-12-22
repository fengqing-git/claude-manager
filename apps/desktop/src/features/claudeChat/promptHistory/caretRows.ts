// Whether the caret stands on the message box's first or last row, as ↑ and ↓ ask before they
// leave the text for the history. Rows the box wraps count as rows, as the arrows move through
// them: a copy of the field, laid out alike but unseen, says where the caret's row is.

export interface CaretRows {
  isFirst: boolean;
  isLast: boolean;
}

/** What lays text out in a field, copied to the unseen copy. */
const LAYOUT = [
  'direction',
  'fontFamily',
  'fontSize',
  'fontStretch',
  'fontStyle',
  'fontVariant',
  'fontWeight',
  'letterSpacing',
  'lineHeight',
  'paddingLeft',
  'paddingRight',
  'tabSize',
  'textIndent',
  'textTransform',
  'wordBreak',
  'wordSpacing',
] as const;

/** The tops of the first row, the caret's and the last, laid out as `field` lays them out. */
function rowTops(
  field: HTMLTextAreaElement,
  at: number,
): Record<'first' | 'caret' | 'last', number> {
  const style = window.getComputedStyle(field);
  const copy = document.createElement('div');
  for (const name of LAYOUT) copy.style[name] = style[name];
  const padding = Number.parseFloat(style.paddingLeft) + Number.parseFloat(style.paddingRight);
  Object.assign(copy.style, {
    position: 'absolute',
    top: '0',
    left: '-9999px',
    visibility: 'hidden',
    boxSizing: 'content-box',
    width: `${Math.max(0, field.clientWidth - (Number.isNaN(padding) ? 0 : padding))}px`,
    whiteSpace: 'pre-wrap',
    overflowWrap: 'break-word',
  });
  const mark = (name: string, text: string) => {
    const span = document.createElement('span');
    span.dataset.mark = name;
    span.textContent = text;
    return span;
  };
  // The caret's mark holds the rest of the text, so the rows wrap as they do in the field; the
  // last one a zero-width space, which makes a row even after a closing line break.
  const first = mark('first', '');
  const caret = mark('caret', field.value.slice(at) || '\u200b');
  const last = mark('last', '\u200b');
  copy.append(first, field.value.slice(0, at), caret, last);
  document.body.append(copy);
  const tops = { first: first.offsetTop, caret: caret.offsetTop, last: last.offsetTop };
  copy.remove();
  return tops;
}

/** Where the caret is among the field's rows; null while text is selected. */
export function caretRows(field: HTMLTextAreaElement): CaretRows | null {
  const { value, selectionStart: at, selectionEnd } = field;
  if (at !== selectionEnd) return null;
  const isFirstLine = !value.slice(0, at).includes('\n');
  const isLastLine = !value.slice(at).includes('\n');
  if (!(isFirstLine || isLastLine) || value === '') {
    return { isFirst: isFirstLine, isLast: isLastLine };
  }
  const tops = rowTops(field, at);
  return {
    isFirst: isFirstLine && tops.caret <= tops.first + 1,
    isLast: isLastLine && tops.caret >= tops.last - 1,
  };
}
