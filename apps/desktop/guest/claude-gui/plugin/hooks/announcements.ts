// The announcements the terminal shows under its logo as a session starts: Claude Code's
// documented `companyAnnouncements` setting, which an organization's administrator sets in its
// managed settings. The view is told what the session's settings hold, and told again when that
// changes: managed settings reach a running session on their own schedule, the person's files on
// save. Only the view hears of them; nothing is added to the conversation.
import type { EngineInterface, Timer } from 'claude-code';
import { hasLink, push } from './channel.ts';

const KEY = 'companyAnnouncements';
/** The setting sets no bound, so the view gets the first ones, each up to this long. */
const MAX_ANNOUNCEMENTS = 10;
const MAX_ANNOUNCEMENT_CHARS = 10_000;
const RECHECK_MS = 60_000;

interface Announcements {
  texts: string[];
  /** The organization's managed settings hold every one of them. */
  isFromOrganization: boolean;
}

/** What the view was last told; it starts out knowing of none. */
let told = JSON.stringify({ texts: [], isFromOrganization: false });
let recheck: Timer | null = null;

/** At most `limit` UTF-16 units, never half of a character. */
function cut(text: string, limit: number): string {
  if (text.length <= limit) return text;
  const last = text.charCodeAt(limit - 1);
  return text.slice(0, last >= 0xd800 && last <= 0xdbff ? limit - 1 : limit);
}

/** The setting's strings as the terminal would show them: each once, blank ones left out. */
function textsOf(value: unknown, limit = MAX_ANNOUNCEMENTS): string[] {
  if (!Array.isArray(value)) return [];
  const texts: string[] = [];
  for (const entry of value) {
    if (typeof entry !== 'string') continue;
    const text = cut(entry.trim(), MAX_ANNOUNCEMENT_CHARS);
    if (text !== '' && !texts.includes(text)) texts.push(text);
    if (texts.length === limit) break;
  }
  return texts;
}

/**
 * Whether every one of `texts` is in the managed settings. Lists from every source are joined, and
 * any settings file, a repository's too, may add to this one: only the organization's own words
 * are said to be its. No when the managed settings cannot be read, so no claim is made.
 */
async function isAllOrganizations($: EngineInterface, texts: string[]): Promise<boolean> {
  try {
    const managed = textsOf(await $.settings.read({ key: KEY, source: 'policy' }), 1000);
    return texts.every((text) => managed.includes(text));
  } catch {
    return false;
  }
}

/** What the settings announce now; null when they cannot be read, which is not the same as none. */
async function readAnnouncements($: EngineInterface): Promise<Announcements | null> {
  let texts: string[];
  try {
    texts = textsOf(await $.settings.read({ key: KEY }));
  } catch {
    return null;
  }
  return { texts, isFromOrganization: texts.length > 0 && (await isAllOrganizations($, texts)) };
}

/** Tells the view what the settings announce, when that is not what it was last told. */
export async function reportAnnouncements($: EngineInterface): Promise<void> {
  if (!hasLink()) return;
  const now = await readAnnouncements($);
  if (now === null || !hasLink()) return;
  const said = JSON.stringify(now);
  if (said === told) return;
  told = said;
  push({ kind: 'company_announcements', ...now });
}

/** Reads the setting once the view is linked, and once a minute after while it stays linked. */
export function watchAnnouncements($: EngineInterface) {
  void reportAnnouncements($);
  if (recheck !== null) return;
  try {
    recheck = $.clock.every(RECHECK_MS, () => {
      void reportAnnouncements($);
    });
    // A clock a plugin above withheld answers with a failure: the setting was then read once.
    void Promise.resolve(recheck).catch(() => undefined);
  } catch {
    recheck = null;
  }
}
