import { type KeyboardEvent, useMemo, useState } from 'react';
import { useChatStore } from './chatStore';
import type { SlashCommand } from './protocol';
import styles from './SlashMenu.module.css';

const MAX_SHOWN = 12;
const ROW_HEIGHT = 24;
const NO_COMMANDS: readonly SlashCommand[] = [];

export interface SlashState {
  matches: readonly SlashCommand[];
  active: number;
  setActive: (index: number) => void;
  onKeyDown: (event: KeyboardEvent, setText: (text: string) => void) => boolean;
}

/** While the box holds only `/word`, offers the commands that start with it. */
export function useSlashMenu(tabId: string, text: string): SlashState {
  const commands = useChatStore((state) => state.chats[tabId]?.commands ?? NO_COMMANDS);
  const [active, setActive] = useState(0);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const query = /^\/([^\s]*)$/.exec(text)?.[1];
  const matches = useMemo(() => {
    if (query === undefined || dismissed === text) return NO_COMMANDS;
    const lower = query.toLowerCase();
    return commands.filter((item) => item.name.toLowerCase().startsWith(lower)).slice(0, MAX_SHOWN);
  }, [commands, query, dismissed, text]);
  const selected = Math.min(active, Math.max(0, matches.length - 1));

  return {
    matches,
    active: selected,
    setActive,
    onKeyDown(event, setText) {
      if (matches.length === 0) return false;
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault();
        const step = event.key === 'ArrowDown' ? 1 : matches.length - 1;
        setActive((selected + step) % matches.length);
        return true;
      }
      // Shift+Tab switches the mode with a menu open too, as in the CLI.
      if ((event.key === 'Tab' || event.key === 'Enter') && !event.shiftKey) {
        const match = matches[selected];
        if (match && text !== `/${match.name}`) {
          event.preventDefault();
          setText(`/${match.name} `);
          setActive(0);
          return true;
        }
      }
      if (event.key === 'Escape') {
        event.preventDefault();
        setDismissed(text);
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
  onPick: (text: string) => void;
}) {
  if (slash.matches.length === 0) return null;
  const description = slash.matches[slash.active]?.description;
  return (
    <div className={styles.slash}>
      <div className={styles.list}>
        {slash.matches.map((item, index) => (
          <button
            key={item.name}
            type="button"
            tabIndex={-1}
            className={styles.row}
            data-active={index === slash.active || undefined}
            onMouseDown={(event) => event.preventDefault()}
            onMouseEnter={() => slash.setActive(index)}
            onClick={() => onPick(`/${item.name} `)}
          >
            <span className={styles.name}>/{item.name}</span>
          </button>
        ))}
      </div>
      {description && (
        <div className={styles.tip} style={{ top: slash.active * ROW_HEIGHT }}>
          {description}
        </div>
      )}
    </div>
  );
}
