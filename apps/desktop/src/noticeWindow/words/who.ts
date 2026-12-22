import type { TFunction } from 'i18next';
import type { DeskNotice, DeskNoticeSource } from '@/ipc/types';
import { plainLine, quotableLine } from '@/lib/plainText';

// Who and what a card is about. Only the daemon fills these in, from the app's own records:
// nothing written on a card has a say in them.

const MOST_NAME = 40;
export const MOST_PLACE = 100;
const MOST_WHAT = 80;

export type Tone = 'ask' | 'ok' | 'danger' | 'warn' | 'quiet';

export function nameOf({ source, brief }: DeskNotice): string {
  const name = source.member?.name ?? source.account?.name ?? source.plugin?.name ?? brief.who;
  return plainLine(name, MOST_NAME);
}

/** The name as a screen reader says it: a plugin may call itself anything, so it says it is one. */
export function spokenNameOf(notice: DeskNotice, t: TFunction): string {
  const name = nameOf(notice);
  const isPlugin = notice.source.plugin !== undefined;
  return isPlugin ? t('notices.pluginNamed', { name: quotableLine(name, MOST_NAME) }) : name;
}

/** What it is about, on one line. */
export function briefOf({ brief }: DeskNotice): string {
  return plainLine(brief.what, MOST_WHAT);
}

/** Which conversation, task or goal, the nearest one there is a name for. */
export function placeOf(source: DeskNoticeSource): string | null {
  const place = source.chat ?? source.task ?? source.goal ?? source.project;
  const clean = plainLine(place ?? '', MOST_PLACE);
  return clean === '' ? null : clean;
}

/** The sign on the picture's corner. */
export function toneOf({ group, body }: DeskNotice): Tone {
  switch (group) {
    case 'needsYou':
      return 'ask';
    case 'finished':
      return 'ok';
    case 'failed':
      return 'danger';
    case 'computer':
      return body.kind === 'quotaRestored' ? 'ok' : body.kind === 'hidden' ? 'quiet' : 'warn';
    default:
      return 'quiet';
  }
}

/** A breath of whose it is, as the color of the card's corner. */
export function hueOf({ member, account, plugin }: DeskNoticeSource): string {
  const avatar = member?.card?.avatar;
  if (avatar && avatar.kind !== 'image') return `var(--member-${avatar.color}-ink)`;
  if (account) return `var(--hue-${account.color})`;
  return plugin || member ? 'var(--hue-graphite)' : 'var(--hue-blue)';
}
