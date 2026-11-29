// The renewal reminder of a team-managed seat (docs/monitoring.md, 到期提醒) for people who use
// Claude Code in a terminal, where the app's dialog never shows. The daemon mirrors the account's
// reminder into the user's `~/.local/state/claude-manager/renewal.json`; on a monitored seat
// (monitor.ts found root's marker) an interactive session reads it as it starts and after each of
// the minute's looks at the marker, so a seat that is not monitored has nothing more to do. While it is there, a band above the prompt says it in the company's words, in
// another tone once the seat has expired, and every `intervalMinutes` a toast says it again,
// except in a session linked to the app's chat view, which shows its own dialog. The band goes
// with the file. Nothing in a `-p` run, and whatever fails is let go quietly.
import type { EngineInterface, On } from 'claude-code';
import { hasLink } from './channel.ts';
import { followLooks, monitoredHome } from './monitor.ts';

const FILE = '.local/state/claude-manager/renewal.json';
const MAX_FILE_BYTES = 64 * 1024;
const MAX_TITLE = 200;
const MAX_BODY = 2000;
const DEFAULT_INTERVAL_MINUTES = 30;
const MIN_INTERVAL_MINUTES = 5;
const MAX_INTERVAL_MINUTES = 1440;
const TOAST_MS = 15_000;
const PLACEHOLDER = /\{(email|date|days)\}/g;
/** Control and format characters but the line break: the invisible ones can disguise text. */
const HIDDEN = /(?!\n)[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu;

type Language = 'en' | 'zh-TW' | 'zh-CN' | 'ja';

interface Words {
  upcomingTitle: string;
  upcomingBody: string;
  expiredTitle: string;
  expiredBody: string;
}

/** The app's own wording (mailboxRenewal), for a company that gave none. */
const WORDS: Record<Language, Words> = {
  en: {
    upcomingTitle: 'Account expiring soon',
    upcomingBody:
      '{email} expires on {date} ({days} left). Contact your company’s finance team to renew it so your work isn’t interrupted.',
    expiredTitle: 'Account expired',
    expiredBody:
      '{email} expired on {date}. Contact your company’s finance team to renew it as soon as possible.',
  },
  'zh-TW': {
    upcomingTitle: '帳號即將到期',
    upcomingBody: '{email} 將於 {date} 到期（剩 {days} 天）。請聯絡公司財務續期，以免影響使用。',
    expiredTitle: '帳號已到期',
    expiredBody: '{email} 已於 {date} 到期。請盡快聯絡公司財務續期。',
  },
  'zh-CN': {
    upcomingTitle: '账号即将到期',
    upcomingBody: '{email} 将于 {date} 到期（剩 {days} 天）。请联系公司财务续期，以免影响使用。',
    expiredTitle: '账号已到期',
    expiredBody: '{email} 已于 {date} 到期。请尽快联系公司财务续期。',
  },
  ja: {
    upcomingTitle: 'アカウントの期限が近づいています',
    upcomingBody:
      '{email} は {date} に期限切れになります（残り {days} 日）。利用に影響が出ないよう、会社の経理担当に更新を依頼してください。',
    expiredTitle: 'アカウントの期限が切れました',
    expiredBody:
      '{email} は {date} に期限切れになりました。早めに会社の経理担当に更新を依頼してください。',
  },
};

/** The reminder as the band and the toast say it. */
export interface Reminder {
  title: string;
  body: string;
  isExpired: boolean;
  intervalMs: number;
  /** Puts the title before the body in the toast's one line. */
  separator: string;
}

/** What the band draws; null without a reminder. */
let shown: Reminder | null = null;
/** When the last toast went up; null since the reminder last went away. */
let toastedAt: number | null = null;

function languageOf(value: unknown): Language {
  return value === 'zh-TW' || value === 'zh-CN' || value === 'ja' ? value : 'en';
}

function textOf(value: unknown, limit: number): string | null {
  if (typeof value !== 'string') return null;
  const text = value.replace(HIDDEN, '').trim();
  return text === '' ? null : Array.from(text).slice(0, limit).join('');
}

/** The date in the interface language, as the app writes it; the day alone where it cannot. */
function dateOf(expiresAt: string, language: Language): string {
  try {
    const formatted = new Intl.DateTimeFormat(language, {
      year: 'numeric',
      month: 'long',
      day: 'numeric',
    }).format(new Date(expiresAt));
    if (formatted !== 'Invalid Date') return formatted;
  } catch {
    // An environment without Intl, or a time it cannot read.
  }
  return expiresAt.slice(0, 10);
}

function fill(template: string, values: Record<'email' | 'date' | 'days', string>): string {
  return template.replace(PLACEHOLDER, (_, name: 'email' | 'date' | 'days') => values[name]);
}

/** The file's reminder in words; null for anything that is not one. */
export function reminderOf(text: string): Reminder | null {
  let file: Record<string, unknown>;
  try {
    const parsed: unknown = JSON.parse(text);
    if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return null;
    file = parsed as Record<string, unknown>;
  } catch {
    return null;
  }
  const { email, expiresAt, expired, daysLeft, intervalMinutes } = file;
  if (
    file.v !== 1 ||
    typeof email !== 'string' ||
    typeof expiresAt !== 'string' ||
    typeof expired !== 'boolean' ||
    typeof daysLeft !== 'number' ||
    !Number.isInteger(daysLeft)
  ) {
    return null;
  }
  const language = languageOf(file.language);
  const words = WORDS[language];
  const days = Math.max(0, daysLeft);
  const values = {
    email: textOf(email, 320) ?? '',
    date: dateOf(expiresAt, language),
    days: language === 'en' ? `${days} ${days === 1 ? 'day' : 'days'}` : String(days),
  };
  const ownDays = { ...values, days: String(days) };
  const title = textOf(file.title, MAX_TITLE);
  const body = textOf(file.body, MAX_BODY);
  const minutes =
    typeof intervalMinutes === 'number' && Number.isFinite(intervalMinutes)
      ? Math.min(MAX_INTERVAL_MINUTES, Math.max(MIN_INTERVAL_MINUTES, Math.round(intervalMinutes)))
      : DEFAULT_INTERVAL_MINUTES;
  return {
    title: fill(title ?? (expired ? words.expiredTitle : words.upcomingTitle), ownDays),
    body:
      body === null
        ? fill(expired ? words.expiredBody : words.upcomingBody, values)
        : fill(body, ownDays),
    isExpired: expired,
    intervalMs: minutes * 60_000,
    separator: language === 'en' ? ': ' : '：',
  };
}

async function readReminder($: EngineInterface): Promise<Reminder | null> {
  const home = await monitoredHome($);
  if (home === null) return null;
  try {
    return reminderOf(await $.fs.read(`${home}/${FILE}`, { length: MAX_FILE_BYTES }));
  } catch {
    return null;
  }
}

/** Shows what the file says now: the band, and a toast once the interval has passed. */
async function check($: EngineInterface) {
  try {
    const reminder = await readReminder($);
    if (JSON.stringify(reminder) !== JSON.stringify(shown)) {
      shown = reminder;
      $.ui.invalidate('ui.render');
    }
    if (reminder === null) {
      toastedAt = null;
      return;
    }
    if (hasLink()) return;
    const now = await $.clock.now();
    if (toastedAt !== null && now - toastedAt < reminder.intervalMs) return;
    toastedAt = now;
    $.ui.toast(`${reminder.title}${reminder.separator}${reminder.body}`, { timeoutMs: TOAST_MS });
  } catch {
    // A reminder that cannot be shown waits for the next look.
  }
}

/** Looks as an interactive session starts, and after each look at the marker. */
export function watchRenewal($: EngineInterface) {
  followLooks(() => {
    void check($);
  });
  void check($);
}

/** The band above the prompt while a reminder is there; it cannot be closed, only collapsed. */
export function registerRenewal(on: On) {
  on('ui.render', { component: 'AbovePrompt' }, ($, e, next) => {
    const reminder = shown;
    if (reminder === null || e.props.hasSurvey) return next(e);
    const { Box, Text } = $.ui.resolve(e);
    const tone = reminder.isExpired ? 'error' : 'warning';
    return (
      <Box key="renewal" flexDirection="column">
        <Text color={tone} weight="bold">
          {reminder.title}
        </Text>
        <Text>{reminder.body}</Text>
      </Box>
    );
  });
}
