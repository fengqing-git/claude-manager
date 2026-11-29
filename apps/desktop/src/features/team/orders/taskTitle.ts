// How a sentence names a task: by its title, quoted the language's way, never by its number
// (T-0012 is for Claude and the daemon only).
import type { TFunction } from 'i18next';
import type { TeamNotificationKind } from '@/ipc/types';
import { nestQuotes, wrapperIn } from '@/lib/quotes';

/** A task's title as a sentence names it: 「登入頁」 in Traditional Chinese, “Login page” in English. */
export function taskName(t: TFunction, title: string): string {
  const wrapper = wrapperIn(t('teamChat.task.titled', { title: '' }));
  return t('teamChat.task.titled', {
    title: nestQuotes(title.trim() || t('teamChat.task.untitled'), wrapper),
  });
}

/**
 * Tasks a sentence names: the titles it knows, quoted, and the rest counted 「2 個任務」, so a
 * task that is gone is never named by its number.
 */
export function taskNames(
  t: TFunction,
  titles: readonly (string | null | undefined)[],
  list: (names: readonly string[]) => string,
): string {
  const known = titles.filter((title): title is string => typeof title === 'string');
  const unknown = titles.length - known.length;
  const names = known.map((title) => taskName(t, title));
  if (unknown > 0) names.push(t('teamChat.task.some', { count: unknown }));
  return list(names);
}

// Not inside a branch or path such as cm/lucky/T-0012-2.
const NUMBER = /(?<![\w./-])T-\d{1,9}(?![\w/-])/g;

/**
 * What Claude Manager wrote about a task (a failure, a pause) as the person reads it. Notices
 * stored before tasks were named by their titles say 「it depends on T-0012 (cancelled)」: each
 * number becomes the task's quoted title, as the daemon writes it now, or 「a task」 once the
 * list no longer has it.
 */
export function withoutTaskNumbers(
  text: string,
  titleOf: (number: string) => string | undefined,
): string {
  return text.replace(NUMBER, (number) => {
    const title = titleOf(number);
    return title === undefined ? 'a task' : `"${title}"`;
  });
}

/** Notices whose words are Claude Manager's own, not a helper's or the person's. */
export const isOwnNotice = (kind: TeamNotificationKind): boolean =>
  kind === 'failed' || kind === 'paused' || kind === 'cancelled';
