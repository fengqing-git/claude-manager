import type { TFunction } from 'i18next';
import { ChevronDown, ChevronUp, Search, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { SHORTCUTS, useShortcuts } from '@/app/shortcuts';
import { IconButton } from '@/ui/IconButton';
import { TextField } from '@/ui/TextField';
import { useChatStore } from '../chatStore';
import { useHistoryStore } from '../history/historyStore';
import { focusPreviewBar } from '../history/SessionPreview';
import { isComposing } from '../kit/isComposing';
import { isShown } from '../kit/isShown';
import { focusMessageBox } from '../kit/messageBox';
import styles from './ChatFindBar.module.css';
import { MAX_FIND_MATCHES } from './findModel';
import {
  type ChatFind,
  closeChatFind,
  FIND_DELAY_MS,
  MAX_QUERY_CHARS,
  openChatFind,
  searchChat,
  stepChatFind,
  useChatFind,
} from './findStore';

/** Where the count stands: nothing until something was looked for. */
export function countText(find: ChatFind | null, text: string, t: TFunction): string | null {
  if (!find || text.trim() === '' || find.foundQuery === null || find.foundQuery.trim() === '') {
    return null;
  }
  if (find.matches.length === 0) return t('terminal.noMatches');
  if (find.isCapped) return t('chat.find.tooMany', { count: MAX_FIND_MATCHES });
  return t('terminal.matches', { index: find.active + 1, count: find.matches.length });
}

/**
 * ⌘F over a chat: finds text anywhere in the conversation drawn, folded parts included, and steps
 * through it with Enter, ⇧Enter, ⌘G and ⇧⌘G. It stands where the terminal's bar does.
 */
export function ChatFindBar({ tabId, onClose }: { tabId: string; onClose: () => void }) {
  const { t } = useTranslation();
  const [text, setText] = useState('');
  const find = useChatFind(tabId);
  const hasEarlier = useChatStore(
    (state) => (state.viewers[tabId]?.viewer.earlier ?? null) !== null,
  );
  // A saved conversation read in the tab's place is another one: this says nothing of it.
  const isPreview = useHistoryStore((state) => Boolean(state.tabs[tabId]?.preview));
  const input = useRef<HTMLInputElement>(null);
  const bar = useRef<HTMLElement>(null);
  const before = useRef<Element | null>(null);
  const hasFocus = useRef(false);
  const pending = useRef<number | null>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: one find per bar, for its whole life.
  useEffect(() => {
    if (!bar.current?.contains(document.activeElement)) before.current = document.activeElement;
    openChatFind(tabId);
    input.current?.focus();
    input.current?.select();
    return () => {
      if (pending.current !== null) window.clearTimeout(pending.current);
      closeChatFind(tabId);
      // Closed by a change of tab or pane: the keyboard goes back only where it can still be used.
      const previous = before.current;
      if (hasFocus.current && previous instanceof HTMLElement && isShown(previous)) {
        previous.focus({ preventScroll: true });
      }
    };
  }, []);

  const flush = (): boolean => {
    if (pending.current === null) return false;
    window.clearTimeout(pending.current);
    pending.current = null;
    searchChat(tabId, input.current?.value ?? text);
    return true;
  };

  const step = (by: 1 | -1) => {
    // A query still waiting for typing to pause is a new one: it starts at its first match.
    if (!flush()) stepChatFind(tabId, by);
  };

  const close = () => {
    hasFocus.current = false;
    onClose();
    const previous = before.current;
    if (previous instanceof HTMLElement && previous.isConnected && isShown(previous)) {
      previous.focus({ preventScroll: true });
    } else if (useHistoryStore.getState().tabs[tabId]?.preview) {
      focusPreviewBar(tabId);
    } else {
      focusMessageBox(tabId);
    }
  };

  useShortcuts([
    {
      shortcut: SHORTCUTS.find,
      run: () => {
        input.current?.focus();
        input.current?.select();
      },
    },
    { shortcut: SHORTCUTS.findNext, run: () => step(1) },
    { shortcut: SHORTCUTS.findPrevious, run: () => step(-1) },
  ]);

  const summary = countText(find, text, t);
  const hasMatches = (find?.matches.length ?? 0) > 0 && text.trim() !== '';
  return (
    <search
      ref={bar}
      className={styles.bar}
      aria-label={t('chat.find.label')}
      onFocus={() => {
        hasFocus.current = true;
      }}
      onBlur={(event) => {
        if (!bar.current?.contains(event.relatedTarget as Node | null)) hasFocus.current = false;
      }}
      onKeyDown={(event) => {
        // Esc on one of the bar's buttons closes it too.
        if (event.key !== 'Escape' || event.defaultPrevented) return;
        event.preventDefault();
        close();
      }}
    >
      <div className={styles.row}>
        <TextField
          aria-label={t('chat.find.label')}
          placeholder={t('chat.find.label')}
          value={text}
          maxLength={MAX_QUERY_CHARS}
          inputRef={input}
          leading={<Search />}
          className={styles.field}
          onChange={(value) => {
            const next = value.slice(0, MAX_QUERY_CHARS);
            setText(next);
            if (pending.current !== null) window.clearTimeout(pending.current);
            pending.current = window.setTimeout(() => {
              pending.current = null;
              searchChat(tabId, next);
            }, FIND_DELAY_MS);
          }}
          onKeyDown={(event) => {
            if (event.key === 'Enter' && !isComposing(event)) {
              step(event.shiftKey ? -1 : 1);
            } else if (event.key === 'Escape') {
              event.preventDefault();
              close();
            } else {
              // ⌘G, ⇧⌘G and ⌘F come through to the bar's shortcuts.
              event.continuePropagation();
            }
          }}
        />
        <span className={styles.count} aria-live="polite">
          {summary}
        </span>
        <IconButton
          size="small"
          label={t('terminal.findPrevious')}
          shortcut={SHORTCUTS.findPrevious.display}
          icon={<ChevronUp />}
          onPress={() => step(-1)}
          isDisabled={!hasMatches}
        />
        <IconButton
          size="small"
          label={t('terminal.findNext')}
          shortcut={SHORTCUTS.findNext.display}
          icon={<ChevronDown />}
          onPress={() => step(1)}
          isDisabled={!hasMatches}
        />
        <IconButton size="small" label={t('terminal.closeFind')} icon={<X />} onPress={close} />
      </div>
      <div aria-live="polite">
        {summary !== null && hasEarlier && !isPreview && (
          <p className={styles.note}>{t('chat.find.earlierNotLoaded')}</p>
        )}
      </div>
    </search>
  );
}
