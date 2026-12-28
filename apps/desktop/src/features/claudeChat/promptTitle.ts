// A conversation's automatic title from its first message: the words the person typed, not the
// wrappers around them. Claude Code wraps pasted text in <pasted_content>, slash commands and
// shell input in tags of their own, and adds reminders and image markers; Claude Manager adds a
// note about attached files, and marks a plugin's words as the plugin's. None of that names the
// conversation, and an attached file's path counts only as the file's name.
// guest/claude-gui/history.py follows the same rules for past sessions.
import { beginsAsPluginWords, pluginWords } from '@/features/plugins/pluginWords';
import { SENT_FILE } from './attachmentNote';

/** The longest title kept; the panel cuts it shorter to fit. */
export const TITLE_LIMIT = 120;

/** Blocks whose content is never the person's own words. */
const WRAPPERS = [
  'system-reminder',
  'command-name',
  'command-message',
  'command-args',
  'command-contents',
  'local-command-stdout',
  'local-command-stderr',
  'local-command-caveat',
  'bash-input',
  'bash-stdout',
  'bash-stderr',
  'task-notification',
  'user-prompt-submit-hook',
  'cm-attachment-note',
];
const WRAPPER_BLOCK = new RegExp(`<(${WRAPPERS.join('|')})\\b[^>]*>[\\s\\S]*?</\\1\\s*>`, 'gi');
/** Its end holds the id of its beginning too. */
const PASTE_BLOCK = /<pasted_content\b[^>]*>([\s\S]*?)(?:<\/pasted_content\b[^>]*>|$)/gi;
const MARKERS = /\[(?:Image|Pasted text) #\d+[^\]\n]*\]/gi;
/** A tag-shaped block that opens the text, such as `<context>…</context>`. */
const LEADING_BLOCK = /^\s*<([A-Za-z][\w:.-]*)\b[^<>]*>[\s\S]*?<\/\1\s*>/;
/** A lone tag where a line starts: an opening, closing or self-closing one, or `<?xml …?>`. */
const LEADING_TAG = /^\s*(?:<\/?[A-Za-z][\w:.-]*(?:\s[^<>]*)?\/?>|<\?[^>]*\?>|<!--[\s\S]*?-->)/;
/** The same where a line ends, such as the `</name>` of `<name>Widget</name>`. */
const TRAILING_TAG = /<\/?[A-Za-z][\w:.-]*(?:\s[^<>]*)?\/?>\s*$/;
const SLASH_COMMAND = /^\s*\/[\w:.-]+(?:\s|$)/;
const HAS_WORDS = /[\p{L}\p{N}]/u;
/** How much of a first message a title is looked for in, as the guest's `history.py` does. */
const SCANNED = 16 * 1024;

export interface PromptTitle {
  title: string | null;
  /** Nothing but pasted text without a line of words: the list says it was pasted. */
  isPasteOnly: boolean;
}

/**
 * The first line of `text` with words in it, once wrappers, tags and markers are gone. What the
 * person typed also loses a tag-shaped block it opens with; pasted text only its tags, line by
 * line, since a pasted document is often one block. A line listing an attached file is not words:
 * the file's name goes into `fileNames`.
 */
function firstLine(text: string, isTyped: boolean, fileNames: string[]): string | null {
  let rest = text.replace(WRAPPER_BLOCK, '\n').replace(MARKERS, ' ');
  for (let found = LEADING_BLOCK.exec(rest); isTyped && found; found = LEADING_BLOCK.exec(rest)) {
    rest = rest.slice(found[0].length);
  }
  for (const raw of rest.split('\n')) {
    let line = raw;
    for (let tag = LEADING_TAG.exec(line); tag; tag = LEADING_TAG.exec(line)) {
      line = line.slice(tag[0].length);
    }
    for (let tag = TRAILING_TAG.exec(line); tag; tag = TRAILING_TAG.exec(line)) {
      line = line.slice(0, tag.index);
    }
    if (SLASH_COMMAND.test(line)) continue;
    const words = line.replace(/\s+/g, ' ').trim();
    const fileName = SENT_FILE.exec(words)?.[2];
    if (fileName) fileNames.push(fileName);
    else if (HAS_WORDS.test(words)) return words.slice(0, TITLE_LIMIT);
  }
  return null;
}

/**
 * What a first message makes a conversation's title: the person's typed words around a paste,
 * else the first line of what was pasted, else the name of the first file attached.
 */
export function promptTitle(text: string): PromptTitle {
  // A conversation a plugin opened goes by what the plugin said, never by its marks.
  const said = pluginWords(text);
  if (said) return promptTitle(said.text);
  if (beginsAsPluginWords(text)) return { title: null, isPasteOnly: false };
  const pasted: string[] = [];
  const fileNames: string[] = [];
  // A title needs only the start; the tag patterns would rescan a huge paste for every tag.
  const head = text.slice(0, SCANNED);
  const typed = head.replace(/\r\n?/g, '\n').replace(PASTE_BLOCK, (_, inner: string) => {
    pasted.push(inner);
    return '\n';
  });
  const own = firstLine(typed, true, fileNames);
  if (own) return { title: own, isPasteOnly: false };
  for (const paste of pasted) {
    const line = firstLine(paste, false, fileNames);
    if (line) return { title: line, isPasteOnly: false };
  }
  const [fileName] = fileNames;
  if (fileName) return { title: fileName.slice(0, TITLE_LIMIT), isPasteOnly: false };
  return { title: null, isPasteOnly: pasted.length > 0 };
}
