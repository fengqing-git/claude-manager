// Quotation as Chinese and Japanese write it: a title put inside 「」 turns its own 「」 into
// 『』, and phrases joined around full-width punctuation carry no space beside it.

const FULL_WIDTH = '「」『』（）〈〉《》【】，。、：；！？';
const SPACE_BEFORE = new RegExp(`[ \\u00a0]+([${FULL_WIDTH}])`, 'g');
const SPACE_AFTER = new RegExp(`([${FULL_WIDTH}])[ \\u00a0]+`, 'g');

const OPENING = /[「『“‘"']/;

/** The opening mark a translated phrase quotes with: 「 in Traditional Chinese, “ in English. */
export function wrapperIn(phrase: string): string {
  return OPENING.exec(phrase)?.[0] ?? '';
}

/**
 * Text going inside quotes. Inside 「」 its own corner quotes step down to 『』 (and 『』 back up
 * to 「」); inside “” or any other wrapper it stays as the person wrote it.
 */
export function nestQuotes(text: string, wrapper = '「'): string {
  if (wrapper !== '「' && wrapper !== '『') return text;
  return text.replace(/[「」『』]/g, (mark) =>
    mark === '「' ? '『' : mark === '」' ? '』' : mark === '『' ? '「' : '」',
  );
}

/**
 * A sentence put together from pieces, with the spaces beside full-width punctuation taken
 * out: 「把 Lucky「報表」 調到「高」」 reads 「把 Lucky「報表」調到「高」」. Latin text never has
 * these marks, so it is left as it is. A piece that brings its own space (「 3 個任務」, so that
 * it stands apart from the characters before it) leaves no double or leading space.
 */
export function tightenPunctuation(text: string): string {
  return text.replace(SPACE_BEFORE, '$1').replace(SPACE_AFTER, '$1').replace(/ {2,}/g, ' ').trim();
}

const LATIN_START = /^[\p{Script=Latin}\d]/u;
const LATIN_END = /[\p{Script=Latin}\d]$/u;

/**
 * A name going into a sentence that puts no space around it, as Chinese and Japanese don't around
 * their own words: 「等前端有空」, 「等 Codex 有空」. `tightenPunctuation` takes out what is too much.
 */
export function spacedName(name: string): string {
  return `${LATIN_START.test(name) ? ' ' : ''}${name}${LATIN_END.test(name) ? ' ' : ''}`;
}
