// A member's `board` calls (docs/crew-board.md〈成員〉) in the words of 駕駛員's own: the name of the
// tool does not say whether it read the board or wrote on it.
import type { TFunction } from 'i18next';
import { tightenPunctuation } from '@/lib/quotes';
import type { ToolChild } from '../chatModel';
import { boardCallOf } from './boardCall';
import { refusalIn } from './crewTools';
import { boardTitle } from './crewWords';

const MEMBER_BOARD = 'mcp__task__board';

/** 「看了討論板」, 「在討論板問了「前端」」; null for a call of another tool. */
export function memberBoardTitle(item: ToolChild, isLive: boolean, t: TFunction): string | null {
  if (item.tool !== MEMBER_BOARD) return null;
  const isRefused = !isLive && refusalIn(item) !== null;
  return tightenPunctuation(
    isRefused
      ? t('crew.call.refused', { what: t('crew.board.call.what') })
      : boardTitle(item, isLive, t),
  );
}

/** What several in one line did, each said once, what a teammate got first; null for another tool's. */
export function memberBoardPhrases(
  items: readonly ToolChild[],
  t: TFunction,
): { text: string; count: number }[] | null {
  const counts = new Map<string, number>();
  const isRead = (item: ToolChild) => boardCallOf(item).op !== 'post';
  const inOrder = [...items].sort((one, other) => Number(isRead(one)) - Number(isRead(other)));
  for (const item of inOrder) {
    const title = memberBoardTitle(item, false, t);
    if (title === null) return null;
    counts.set(title, (counts.get(title) ?? 0) + 1);
  }
  return [...counts].map(([text, count]) => ({ text, count }));
}
