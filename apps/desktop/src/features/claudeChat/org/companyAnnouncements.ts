// The announcements Claude Code shows under its logo as a session starts: its documented
// `companyAnnouncements` setting, which an organization sets in its managed settings. The plugin
// reads them from the session's settings (guest/claude-gui/plugin/hooks/announcements.ts); they
// come from Linux, so here they are bounded and made plain text before anything draws them.

const MAX_ANNOUNCEMENTS = 10;
const MAX_ANNOUNCEMENT_CHARS = 10_000;
/**
 * Control characters but the line break and the tab, the ones that turn text around, and half
 * characters (a surrogate without its pair).
 */
const UNSHOWN = /[\p{Cc}\p{Bidi_Control}\p{Cs}]/gu;
const KEPT = new Set(['\n', '\t']);

export interface CompanyAnnouncements {
  /** Each announcement as written, its line breaks kept; never empty. */
  texts: readonly string[];
  /** The organization's managed settings hold every one of them. */
  isFromOrganization: boolean;
}

/** At most `limit` UTF-16 units, never half of a character. */
function cut(text: string, limit: number): string {
  if (text.length <= limit) return text;
  const last = text.charCodeAt(limit - 1);
  return text.slice(0, last >= 0xd800 && last <= 0xdbff ? limit - 1 : limit);
}

function plainText(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  const text = cut(
    value
      .slice(0, MAX_ANNOUNCEMENT_CHARS * 2)
      .replace(/\r\n?/g, '\n')
      .replace(UNSHOWN, (found) => (KEPT.has(found) ? found : ''))
      .trim(),
    MAX_ANNOUNCEMENT_CHARS,
  );
  return text === '' ? null : text;
}

/** The plugin's `company_announcements` event; null for anything of another shape. */
export function parseCompanyAnnouncements(
  raw: Record<string, unknown>,
): { texts: string[]; isFromOrganization: boolean } | null {
  if (!Array.isArray(raw.texts)) return null;
  const texts: string[] = [];
  for (const entry of raw.texts.slice(0, MAX_ANNOUNCEMENTS)) {
    const text = plainText(entry);
    if (text !== null && !texts.includes(text)) texts.push(text);
  }
  return { texts, isFromOrganization: raw.isFromOrganization === true };
}

function isSame(a: CompanyAnnouncements, b: CompanyAnnouncements): boolean {
  return (
    a.isFromOrganization === b.isFromOrganization &&
    a.texts.length === b.texts.length &&
    a.texts.every((text, index) => text === b.texts[index])
  );
}

/** What a tab shows after the plugin's word; the very same value when nothing changed. */
export function nextAnnouncements(
  current: CompanyAnnouncements | null,
  told: { texts: readonly string[]; isFromOrganization: boolean },
): CompanyAnnouncements | null {
  if (told.texts.length === 0) return null;
  const next = { texts: told.texts, isFromOrganization: told.isFromOrganization };
  return current && isSame(current, next) ? current : next;
}
