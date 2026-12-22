import {
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react';
import { type FileEntry, listFiles } from './fileList';
import { insertMention, mentionAt } from './mentions';

/** The list asks again this long after typing stops; the first ask goes at once. */
const ASK_AGAIN_MS = 100;
/** No answer by then, and the list says it is still listing. */
const SLOW_MS = 150;
const NO_ROWS: readonly FileEntry[] = [];
const NO_EXTRA: readonly MentionItem[] = [];

/** Something other than a file the box can name with `@`, as a team's role or member. */
export interface MentionItem {
  key: string;
  /** What is shown, matched against what follows the `@`, and put after it. */
  name: string;
  icon?: ReactNode;
  /** A quiet word after the name. */
  detail?: string;
}

/**
 * A list of its own above the files, as the 協作 box has: `extra` under its heading, then the
 * files under theirs, or none when `files` is null (nothing to list them from). The account
 * chat gives none, and its list stays files alone.
 */
export interface MentionGroups {
  extra: { label: string; items: readonly MentionItem[] };
  files: { label: string } | null;
  /** The quiet line when nothing in either matches. */
  emptyText: string;
}

export type MentionLine = 'loading' | 'empty' | 'failed';

/** Text and where the caret goes in it. */
export interface TextAt {
  text: string;
  caret: number;
}

export interface MentionState {
  /** The list is on screen. */
  isOpen: boolean;
  listId: string;
  /** The extra list's heading and its matches, ahead of the files; null without one. */
  extra: { label: string; rows: readonly MentionItem[] } | null;
  /** The files' heading where there is an extra list; null otherwise or without files. */
  filesLabel: string | null;
  rows: readonly FileEntry[];
  /** Over the extra rows first, then the files'. */
  active: number;
  /** In place of `chat.mention.empty`, for a list that is more than files. */
  emptyText: string | null;
  /** The quiet line in place of rows; `isPartial` adds one after them. */
  line: MentionLine | null;
  isPartial: boolean;
  /** Where the caret is in the box's text; null while some of it is selected. */
  caret: number | null;
  optionId: (index: number) => string;
  setActive: (index: number) => void;
  pick: (index: number) => void;
  /** Handles a key of the message box; true when the list took it. */
  onKeyDown: (event: KeyboardEvent) => boolean;
  /** The box's text or caret moved: where the caret is now decides whether the list shows. */
  track: () => void;
  /** Text the box is about to hold, with the caret where the caller put it. */
  note: (next: TextAt) => void;
  /** For the message box: its tie to the list, and what keeps the caret known. */
  fieldProps: {
    'aria-controls'?: string;
    'aria-expanded'?: boolean;
    'aria-activedescendant'?: string;
    'aria-autocomplete'?: 'list';
    onSelect: () => void;
    onBlur: () => void;
    onCompositionStart: () => void;
    onCompositionEnd: () => void;
  };
}

interface Answer {
  rows: readonly FileEntry[];
  isPartial: boolean;
  line: 'empty' | 'failed' | null;
}

/** `@` typed at `caret`, after a space when the word before it would swallow it. */
export function withMentionStart(text: string, caret: number): TextAt {
  const at = Math.max(0, Math.min(caret, text.length));
  const before = text.slice(0, at);
  const lead = before === '' || /\s$/.test(before) ? '@' : ' @';
  return { text: `${before}${lead}${text.slice(at)}`, caret: at + lead.length };
}

/** The items whose name holds what follows the `@`, in their order. */
function matchingItems(items: readonly MentionItem[], query: string): readonly MentionItem[] {
  const wanted = query.toLocaleLowerCase();
  if (wanted === '') return items;
  return items.filter((item) => item.name.toLocaleLowerCase().includes(wanted));
}

const hasModifier = (event: KeyboardEvent) =>
  event.shiftKey || event.metaKey || event.ctrlKey || event.altKey;

/**
 * The `@` file list of a message box: while the caret is in a mention token it asks the
 * session's folder for matches and offers them, best first. `onInsert` receives the text with
 * the chosen path in place of the token.
 */
export function useMentionMenu(
  tabId: string,
  field: RefObject<HTMLTextAreaElement | null>,
  text: string,
  {
    isEnabled,
    onInsert,
    groups,
  }: { isEnabled: boolean; onInsert: (next: TextAt) => void; groups?: MentionGroups },
): MentionState {
  const listsFiles = groups === undefined || groups.files !== null;
  const listId = useId();
  // The caret only counts for the text it was read in: a value set from elsewhere puts it at the end.
  const [selection, setSelection] = useState<{ text: string; caret: number | null }>({
    text: '',
    caret: null,
  });
  const [isComposingText, setIsComposingText] = useState(false);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [isSlow, setIsSlow] = useState(false);
  const [active, setActive] = useState(0);
  const asked = useRef(0);
  const hasAsked = useRef(false);

  const caret = selection.text === text ? selection.caret : text.length;
  const token = isEnabled && !isComposingText && caret !== null ? mentionAt(text, caret) : null;
  const tokenKey = token ? `${token.start}:${token.query}` : null;
  const isActive = token !== null && tokenKey !== dismissed;
  const query = isActive ? token.query : null;

  useEffect(() => {
    if (query === null || !listsFiles) {
      asked.current += 1;
      hasAsked.current = false;
      setAnswer(null);
      setIsSlow(false);
      // Nothing to wait for: the highlight starts at the top of what the new words match.
      if (query !== null) setActive(0);
      return;
    }
    const id = ++asked.current;
    let slow: number | undefined;
    const ask = window.setTimeout(
      () => {
        hasAsked.current = true;
        slow = window.setTimeout(() => {
          if (asked.current === id) setIsSlow(true);
        }, SLOW_MS);
        void listFiles(tabId, query)
          .catch(() => null)
          .then((list) => {
            if (asked.current !== id) return;
            window.clearTimeout(slow);
            setIsSlow(false);
            setActive(0);
            setAnswer(
              list
                ? {
                    rows: list.entries,
                    isPartial: list.isPartial,
                    line: list.entries.length === 0 ? 'empty' : null,
                  }
                : { rows: NO_ROWS, isPartial: false, line: 'failed' },
            );
          });
      },
      hasAsked.current ? ASK_AGAIN_MS : 0,
    );
    return () => {
      window.clearTimeout(ask);
      window.clearTimeout(slow);
    };
  }, [tabId, query, listsFiles]);

  const rows = isActive && listsFiles ? (answer?.rows ?? NO_ROWS) : NO_ROWS;
  const extraRows =
    isActive && groups && query !== null ? matchingItems(groups.extra.items, query) : NO_EXTRA;
  const fileLine: MentionLine | null = !isActive
    ? null
    : !listsFiles
      ? 'empty'
      : rows.length === 0 && isSlow
        ? 'loading'
        : (answer?.line ?? null);
  // Beside rows of its own, files that are not there (or could not be listed) say nothing.
  const line: MentionLine | null = extraRows.length > 0 && fileLine !== 'loading' ? null : fileLine;
  const isPartial = isActive && answer?.isPartial === true;
  const total = extraRows.length + rows.length;
  const isOpen = total > 0 || line !== null;
  const selected = Math.min(active, Math.max(0, total - 1));
  const optionId = (index: number) => `${listId}-${index}`;

  const track = () => {
    const element = field.current;
    if (!element) return;
    const isCollapsed = element.selectionStart === element.selectionEnd;
    setSelection({ text: element.value, caret: isCollapsed ? element.selectionStart : null });
  };

  const note = (next: TextAt) => setSelection(next);

  const pick = (index: number) => {
    if (!token) return;
    const item = extraRows[index];
    const entry = item ? { name: item.name } : rows[index - extraRows.length];
    if (!entry) return;
    const next = insertMention(text, token, entry);
    note(next);
    onInsert(next);
  };

  const dismiss = () => {
    if (tokenKey !== null) setDismissed(tokenKey);
  };

  return {
    isOpen,
    listId,
    extra: groups ? { label: groups.extra.label, rows: extraRows } : null,
    filesLabel: groups?.files?.label ?? null,
    rows,
    active: selected,
    emptyText: groups?.emptyText ?? null,
    line,
    isPartial,
    caret,
    optionId,
    setActive,
    pick,
    track,
    note,
    onKeyDown(event) {
      if (!isActive) return false;
      if (!isOpen) {
        // Esc before the list could show: it never shows for this token, and Esc goes on as usual.
        if (event.key === 'Escape') dismiss();
        return false;
      }
      if (event.key === 'Escape') {
        event.preventDefault();
        dismiss();
        return true;
      }
      if (total === 0 || hasModifier(event)) return false;
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault();
        const step = event.key === 'ArrowDown' ? 1 : total - 1;
        setActive((selected + step) % total);
        return true;
      }
      // Shift+Tab switches the mode with a menu open too, as in the CLI.
      if (event.key === 'Enter' || (event.key === 'Tab' && !event.shiftKey)) {
        event.preventDefault();
        pick(selected);
        return true;
      }
      return false;
    },
    fieldProps: {
      ...(isOpen
        ? {
            'aria-controls': listId,
            'aria-expanded': true,
            'aria-autocomplete': 'list' as const,
            ...(total > 0 ? { 'aria-activedescendant': optionId(selected) } : {}),
          }
        : {}),
      onSelect: track,
      onBlur: dismiss,
      onCompositionStart: () => setIsComposingText(true),
      onCompositionEnd: () => setIsComposingText(false),
    },
  };
}
