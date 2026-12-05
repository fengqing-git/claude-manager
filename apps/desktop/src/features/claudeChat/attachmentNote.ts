// What a message with files says after its words, and taking Claude Manager's note out of it again
// wherever the app shows or reuses a message: Claude reads the note, the person never sees it.

const OPEN = '<cm-attachment-note>';

const NOTE = `${OPEN}
Added by Claude Manager, not typed by the person; keep replying in their language.
The files listed above are the attachments: copies in a temporary folder cleared after 30 days; the originals stay on the person's computer.
Before reading one, check its size (bytes or lines). Don't read a large file whole: read the part you need, or extract it with a script, so it doesn't fill your context.
If you change a file, tell the person where the changed copy is.
</cm-attachment-note>`;

const ESCAPED = NOTE.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
/** A whole note where it ends a message: the last, or one of several the daemon sent as one. */
const WHOLE = new RegExp(`\\n${ESCAPED}(?:(?=\\n)|\\s*$)`, 'g');

/** A line that is the path of a file attached earlier, as `withAttachments` writes one. */
const ATTACHED = /^- \/\S*\/\.cache\/cm\/attachments\/\S+[^\S\n]*$/m;
/**
 * The same for one file the daemon saved, in a folder it names: the view draws it as a file, and a
 * title takes its name.
 */
export const SENT_FILE = /^- (\/\S*\/\.cache\/cm\/attachments\/[0-9a-f]{32}\/([^/\s]+))[^\S\n]*$/;

export interface SentFile {
  path: string;
  name: string;
}

/**
 * A sent message's words, and the files it lists after them, so the view can draw each as a file
 * instead of its long path. Paths with words after them stay in the words.
 */
export function splitAttachedFiles(text: string): { words: string; files: SentFile[] } {
  const lines = text.split('\n');
  const found = new Map<string, SentFile>();
  let end = lines.length;
  for (let at = lines.length - 1; at >= 0; at -= 1) {
    const line = lines[at] ?? '';
    const [, path, name] = SENT_FILE.exec(line) ?? [];
    if (path && name) {
      found.set(path, { path, name });
      end = at;
    } else if (line.trim() !== '') break;
  }
  if (found.size === 0) return { words: text, files: [] };
  return { words: lines.slice(0, end).join('\n').trimEnd(), files: [...found.values()].reverse() };
}

/**
 * The message as sent: the words, the path of each new file in the account's Linux on a line of its
 * own, then the note. The paths are plain, so Claude reads what it needs of a file, where an `@`
 * would put much of it in the context at once. The `- ` keeps the CLI from taking an image's path
 * for an image to show. Words that already list attached files, as a message taken back or rewound
 * does, get the note too: once either way, at the end.
 */
export function withAttachments(text: string, paths: readonly string[]): string {
  if (paths.length === 0 && !ATTACHED.test(text)) return text;
  const lines = paths.map((path) => `- ${path}`);
  return [withoutAttachmentNote(text), ...lines, NOTE].filter(Boolean).join('\n');
}

/**
 * `text` without the note, and otherwise as it is. `isCut`: it is only the start of a message, and
 * may stop inside the note.
 */
export function withoutAttachmentNote(text: string, isCut = false): string {
  const kept = text.replace(WHOLE, '');
  if (!isCut) return kept;
  const open = kept.lastIndexOf(`\n${OPEN}`);
  const at = open < 0 ? kept.lastIndexOf('\n<') : open;
  return at >= 0 && `\n${NOTE}`.startsWith(kept.slice(at)) ? kept.slice(0, at) : kept;
}
