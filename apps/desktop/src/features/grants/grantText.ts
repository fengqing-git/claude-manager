import type { TFunction } from 'i18next';
import type { PluginGrantRecord } from '@/ipc/types';
import { joinedCjk } from '@/lib/format';
import { MAX_NAME_CHARS, plainLine, quotableLine } from '@/lib/plainText';

/** As the daemon cuts what the plugin says of the other side. */
const MAX_PEER_CHARS = 80;
const MAX_DETAIL_CHARS = 160;

/** Who asks and who it is for, both written by others: a line of plain text each. */
export function namesOf(grant: { name: string; peerLabel: string; peerDetail?: string }) {
  return {
    plugin: plainLine(grant.name, MAX_NAME_CHARS),
    peer: plainLine(grant.peerLabel, MAX_PEER_CHARS),
    detail: plainLine(grant.peerDetail ?? '', MAX_DETAIL_CHARS),
  };
}

/** The other side's name within a sentence, between quotation marks. */
export function peerInQuotes(grant: { peerLabel: string }): string {
  return quotableLine(grant.peerLabel, MAX_PEER_CHARS);
}

/** 「官方」 as the names of Claude Manager's own plugins write it, in any of its languages. */
const SAYS_OFFICIAL = /官方|公式|\bofficial\b/i;

/**
 * The plugin a session goes through. Only official ones may ask for a session, so each is said
 * to be one, unless its name already does.
 */
export function sourceText(plugin: string, t: TFunction): string {
  return SAYS_OFFICIAL.test(plugin) ? plugin : t('grants.bar.source', { plugin });
}

const SHORT_CHARS = 24;

/**
 * A name others wrote, as part of a title's sentence: short, so it pushes nothing else away, in
 * one piece, and without marks that would end the quotation around it.
 */
export function nameInTitle(name: string): string {
  return quotableLine(name, SHORT_CHARS).replaceAll(' ', '\u00a0');
}

const two = (value: number) => String(value).padStart(2, '0');

/** A session's length as a clock shows it: 00:12:34. Always as wide, so nothing beside it moves. */
export function clockOf(milliseconds: number): string {
  const seconds = Math.max(0, Math.floor(milliseconds / 1000));
  return [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
    .map(two)
    .join(':');
}

/** Seconds left to answer: 1:24. */
export function countdownOf(seconds: number): string {
  return `${Math.floor(seconds / 60)}:${two(seconds % 60)}`;
}

/** How long it lasted, from the first connection on; null for one that never started. */
export function lastedOf(record: PluginGrantRecord): number | null {
  if (!record.startedAt || !record.endedAt) return null;
  return Math.max(0, Date.parse(record.endedAt) - Date.parse(record.startedAt));
}

/** Why it is over, in words; a reason newer than this app (`other`) just says that it is. */
export function reasonText(record: PluginGrantRecord, t: TFunction): string {
  const { reason = 'other' } = record;
  // Before an answer, what the plugin ended was its own request.
  if (reason === 'byPlugin' && !record.allowedAt) return t('grants.reason.withdrawn');
  // Nobody was connected yet to be disconnected.
  if (reason === 'byPerson' && !record.startedAt) return t('grants.reason.revoked');
  return t(`grants.reason.${reason}`);
}

/** What to say of a session that just ended, by how far it came; null after the person's no. */
export function endedTitle(record: PluginGrantRecord, t: TFunction): string | null {
  const { peer } = namesOf(record);
  const say = (
    key: 'byPerson' | 'revoked' | 'active' | 'waiting' | 'withdrawn' | 'asking' | 'unanswered',
  ): string => joinedCjk(t(`grants.ended.${key}`, { peer: nameInTitle(peer) }));
  if (record.reason === 'refused') return null;
  if (record.reason === 'byPerson') return say(record.startedAt ? 'byPerson' : 'revoked');
  if (record.startedAt) return say('active');
  // It fails as the person allows it, before that counts as allowed.
  if (record.allowedAt || record.reason === 'failed') return say('waiting');
  if (record.reason === 'unanswered') return say('unanswered');
  return say(record.reason === 'byPlugin' ? 'withdrawn' : 'asking');
}

const REFUSED = {
  'instance.delete': 'deleteAccount',
  'instance.stopAll': 'stopAccounts',
  'system.shutdown': 'stopService',
  'system.reset': 'removeData',
  'backup.': 'backup',
  'account.archive.': 'copyAccount',
  'auth.': 'signIn',
  'profile.': 'profile',
  'update.': 'update',
  'remote.': 'phone',
  'plugin.': 'plugins',
  'store.': 'plugins',
  'developer.': 'developer',
  'folder.': 'folders',
  'crew.giveFolder': 'folders',
  'ssh.': 'ssh',
  'sshServer.': 'ssh',
  'shortcuts.': 'commands',
  'port.': 'ports',
  // Refused only when it carries voice settings.
  'prefs.update': 'voiceSettings',
  'voice.': 'voice',
  'proxy.': 'proxy',
} as const;

/** What a method this computer kept to itself would have done; null for one without words here. */
export function refusedText(method: string, t: TFunction): string | null {
  for (const [name, key] of Object.entries(REFUSED)) {
    const isIt = name.endsWith('.') ? method.startsWith(name) : method === name;
    if (isIt) return t(`grants.refused.${key}`);
  }
  return null;
}
