const HEADING = /^#{1,6}\s+/;
const LIST_MARKER = /^(?:[-*+]|\d+[.)])\s+/;
const QUOTE = /^>\s?/;
const LINK = /!?\[([^\]]*)\]\([^)]*\)/g;
// Underscores stay: snake_case names are more common in reports than _emphasis_.
const EMPHASIS = /(\*\*|\*|~~)(\S(?:[^*~]*?\S)?)\1/g;
const CODE = /`+([^`]*)`+/g;
const SENTENCE_END = /([。！？]|[.!?](?=\s|$))/;

/**
 * The first thing a Markdown report says, as plain words on one line: headings, list numbers,
 * emphasis and code marks gone, cut at the end of its first sentence.
 */
export function plainSummary(markdown: string | undefined): string {
  if (!markdown) return '';
  const line = markdown
    .split('\n')
    .map((text) => text.trim())
    .find((text) => text && !HEADING.test(text) && !/^```/.test(text) && !/^[-*_]{3,}$/.test(text));
  if (!line) return '';
  const plain = line
    .replace(QUOTE, '')
    .replace(LIST_MARKER, '')
    .replace(LINK, '$1')
    .replace(CODE, '$1')
    .replace(EMPHASIS, '$2')
    .replace(/\s+/g, ' ')
    .trim();
  const end = SENTENCE_END.exec(plain);
  return end ? plain.slice(0, end.index + end[0].length) : plain;
}
