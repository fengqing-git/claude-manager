import { type KeyboardEvent, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useChatStore } from './chatStore';
import type { TextAt } from './mention/useMentionMenu';
import type { SlashCommand } from './protocol';
import styles from './SlashMenu.module.css';
import { commandWordAt, withCommand, withoutCommandStart } from './slash/commandWord';
import { matchingCommands } from './slash/matchingCommands';
import { slashRoute } from './slashRoutes';

/** The rows in view at once and their height, as the stylesheet has them; the rest scroll. */
const SHOWN_ROWS = 12;
const ROW_HEIGHT = 24;
const NO_COMMANDS: readonly SlashCommand[] = [];

interface Highlight {
  /** What was typed when it moved: other words start from the top again. */
  word: string | null;
  index: number;
  by: 'keys' | 'pointer' | null;
}

export interface SlashState {
  matches: readonly SlashCommand[];
  active: number;
  /** The pointer moved the highlight last, so the list stays where it is scrolled. */
  isPointed: boolean;
  /** The pointer moved onto a row. */
  point: (index: number) => void;
  /** What the box holds once the command of this name is taken. */
  complete: (name: string) => TextAt;
  onKeyDown: (event: KeyboardEvent, put: (next: TextAt) => void) => boolean;
}

/** A name typed whole: one Claude Code lists, or one this app answers or shows its terminal for. */
function isWholeName(commands: readonly SlashCommand[], word: string): boolean {
  const route = slashRoute(`/${word}`);
  return (route !== null && route !== 'pass') || commands.some((item) => item.name === word);
}

/** While the caret is in the `/word` the text starts with, offers the commands it could be. */
export function useSlashMenu(tabId: string, text: string, caret: number | null): SlashState {
  const commands = useChatStore((state) => state.chats[tabId]?.commands ?? NO_COMMANDS);
  const [highlight, setHighlight] = useState<Highlight>({ word: null, index: 0, by: null });
  const [dismissed, setDismissed] = useState<string | null>(null);
  const word = commandWordAt(text, caret);
  const isWhole = word !== null && isWholeName(commands, word);
  // A whole name with words after it is not being typed: ↑ and ↓ stay the text's there.
  const isSettled = isWhole && text.length > word.length + 1;
  const query = dismissed === text || isSettled ? null : word;
  const matches = useMemo(
    () => (query === null ? NO_COMMANDS : matchingCommands(commands, query)),
    [commands, query],
  );
  const moved = highlight.word === word ? highlight : null;
  const selected = Math.min(moved?.index ?? 0, Math.max(0, matches.length - 1));

  return {
    matches,
    active: selected,
    isPointed: moved?.by === 'pointer',
    point: (index) => setHighlight({ word, index, by: 'pointer' }),
    complete: (name) => withCommand(text, name),
    onKeyDown(event, put) {
      if (matches.length === 0) return false;
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault();
        const step = event.key === 'ArrowDown' ? 1 : matches.length - 1;
        setHighlight({ word, index: (selected + step) % matches.length, by: 'keys' });
        return true;
      }
      // Shift+Tab switches the mode with a menu open too, as in the CLI.
      if ((event.key === 'Tab' || event.key === 'Enter') && !event.shiftKey) {
        const match = matches[selected];
        // Enter sends a name typed whole: only the arrows choose another command over it.
        const isSent = event.key === 'Enter' && isWhole && moved?.by !== 'keys';
        if (match && match.name !== word && !isSent) {
          event.preventDefault();
          put(withCommand(text, match.name));
          return true;
        }
      }
      if (event.key === 'Escape') {
        event.preventDefault();
        // The words behind a `/` that named nothing go back as they were: sent, they would be lost.
        const words = withoutCommandStart(text);
        if (words) put(words);
        else setDismissed(text);
        return true;
      }
      return false;
    },
  };
}

export function SlashMenu({
  slash,
  onPick,
}: {
  slash: SlashState;
  onPick: (next: TextAt) => void;
}) {
  const { matches, active, isPointed } = slash;
  const list = useRef<HTMLDivElement>(null);
  const [scrolled, setScrolled] = useState(0);

  // The row the keys reach comes into view, and the first one as typing changes the list.
  useLayoutEffect(() => {
    const element = list.current;
    if (!element || isPointed || matches.length === 0) return;
    const top = active * ROW_HEIGHT;
    const bottom = top - (SHOWN_ROWS - 1) * ROW_HEIGHT;
    element.scrollTop = Math.min(top, Math.max(bottom, element.scrollTop));
    setScrolled(element.scrollTop);
  }, [matches, active, isPointed]);

  if (matches.length === 0) return null;
  const description = matches[active]?.description;
  const tipTop = active * ROW_HEIGHT - scrolled;
  const isRowInView = tipTop > -ROW_HEIGHT && tipTop < SHOWN_ROWS * ROW_HEIGHT;
  return (
    <div className={styles.slash}>
      <div
        ref={list}
        className={styles.list}
        onScroll={(event) => setScrolled(event.currentTarget.scrollTop)}
      >
        {matches.map((item, index) => (
          <button
            key={item.name}
            type="button"
            tabIndex={-1}
            className={styles.row}
            data-active={index === active || undefined}
            onMouseDown={(event) => event.preventDefault()}
            onMouseMove={(event) => {
              // Rows that scroll under a pointer at rest leave the highlight to the keys.
              const isMoving = event.movementX !== 0 || event.movementY !== 0;
              if (isMoving && index !== active) slash.point(index);
            }}
            onClick={() => onPick(slash.complete(item.name))}
          >
            <span className={styles.name}>/{item.name}</span>
          </button>
        ))}
      </div>
      {description && isRowInView && (
        <div className={styles.tip} style={{ top: tipTop }}>
          {description}
        </div>
      )}
    </div>
  );
}
