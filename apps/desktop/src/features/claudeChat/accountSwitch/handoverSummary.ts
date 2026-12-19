import type { TFunction } from 'i18next';
import type { ChatItem } from '../chatModel';

/** The most a summary holds, so that the new conversation's box takes it whole. */
export const MAX_SUMMARY_CHARS = 6000;
/** How many of the latest messages it goes back over. */
const RECENT_MESSAGES = 10;
const FIRST_CHARS = 1500;
const MESSAGE_CHARS = 600;

type Said = Extract<ChatItem, { kind: 'user' } | { kind: 'assistant' }>;

const length = (text: string) => [...text].length;

function cut(text: string, max: number): string {
  const chars = [...text.trim()];
  return chars.length <= max
    ? chars.join('')
    : `${chars
        .slice(0, max - 1)
        .join('')
        .trimEnd()}…`;
}

function isSaid(item: ChatItem): item is Said {
  if (item.kind !== 'user' && item.kind !== 'assistant') return false;
  return !(item.kind === 'user' && item.isReport) && item.text.trim() !== '';
}

/**
 * The conversation so far, for a new one to go on from: its first request when all of it is at
 * hand, then its latest messages, each cut short; `MAX_SUMMARY_CHARS` at most in all, the oldest
 * of the latest left out first.
 */
export function handoverSummary(
  items: readonly ChatItem[],
  isWhole: boolean,
  t: TFunction,
): string {
  const said = items.filter(isSaid);
  const first = isWhole ? said.find((item) => item.kind === 'user') : undefined;
  const parts = [t('crossAccount.notice.summary.header')];
  if (first) {
    parts.push(`${t('crossAccount.notice.summary.first')}\n${cut(first.text, FIRST_CHARS)}`);
  }
  const heading = t('crossAccount.notice.summary.recent');
  let room = MAX_SUMMARY_CHARS - length(parts.join('\n\n')) - length(heading) - 3;
  const lines: string[] = [];
  for (const item of said.slice(-RECENT_MESSAGES).reverse()) {
    if (item === first) continue;
    const line = t('crossAccount.notice.summary.line', {
      who: t(
        item.kind === 'user'
          ? 'crossAccount.notice.summary.you'
          : 'crossAccount.notice.summary.claude',
      ),
      text: cut(item.text, MESSAGE_CHARS),
    });
    if (length(line) + 1 > room) break;
    room -= length(line) + 1;
    lines.unshift(line);
  }
  if (lines.length > 0) parts.push(`${heading}\n${lines.join('\n')}`);
  return parts.join('\n\n');
}
