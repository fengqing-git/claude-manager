// What runs, or is let through, as the cards that ask about it show it: whatever a reader would not
// see is named, so nothing is approved unread. `CommandPieces` draws it.

export interface CommandPart {
  text: string;
  /** A character that shows as nothing, or as a plain space, written as its code point. */
  isHidden: boolean;
}

/**
 * Every space but the plain one, every control, format or unassigned character, and blank
 * letters. An emoji's own presentation selector is let through.
 */
const HIDDEN =
  /(?![\n\t ]|(?<=\p{Extended_Pictographic})\u{FE0F})[\s\p{Cc}\p{Cf}\p{Co}\p{Cn}\p{Default_Ignorable_Code_Point}\u{2800}]/gu;

export function commandParts(command: string): CommandPart[] {
  const parts: CommandPart[] = [];
  let end = 0;
  for (const match of command.matchAll(HIDDEN)) {
    if (match.index > end) {
      parts.push({ text: command.slice(end, match.index), isHidden: false });
    }
    const code = (match[0].codePointAt(0) ?? 0).toString(16).toUpperCase().padStart(4, '0');
    parts.push({ text: `⟨U+${code}⟩`, isHidden: true });
    end = match.index + match[0].length;
  }
  if (end < command.length) parts.push({ text: command.slice(end), isHidden: false });
  return parts;
}
