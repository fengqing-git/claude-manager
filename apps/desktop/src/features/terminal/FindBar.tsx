import { ChevronDown, ChevronUp, Search, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { SHORTCUTS, useShortcuts } from '@/app/shortcuts';
import { IconButton } from '@/ui/IconButton';
import { TextField } from '@/ui/TextField';
import styles from './FindBar.module.css';
import { focusTerminal } from './terminalRegistry';
import { clearSearch, findInTerminal, type SearchResult } from './terminalSearch';

const DECORATIONS = {
  matchBackground: '#ffd60a55',
  matchOverviewRuler: '#ffd60a',
  activeMatchBackground: '#ff9f0aaa',
  activeMatchColorOverviewRuler: '#ff9f0a',
};

/** ⌘F: find text in the active terminal's scrollback; ⌘G and ⇧⌘G step through matches. */
export function FindBar({ tabId, onClose }: { tabId: string; onClose: () => void }) {
  const { t } = useTranslation();
  const [query, setQuery] = useState('');
  const [result, setResult] = useState<SearchResult | null>(null);
  const input = useRef<HTMLInputElement>(null);

  const run = async (direction: 'next' | 'previous', text = query) => {
    setResult(await findInTerminal(tabId, text, direction, DECORATIONS));
  };

  const close = () => {
    clearSearch(tabId);
    onClose();
    focusTerminal(tabId);
  };

  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);

  useShortcuts([
    { shortcut: SHORTCUTS.find, run: () => input.current?.select() },
    { shortcut: SHORTCUTS.findNext, run: () => void run('next') },
    { shortcut: SHORTCUTS.findPrevious, run: () => void run('previous') },
  ]);

  const summary =
    result === null || query.length === 0
      ? null
      : result.count === 0
        ? t('terminal.noMatches')
        : t('terminal.matches', { index: result.index + 1, count: result.count });

  return (
    <search className={styles.bar} aria-label={t('terminal.find')}>
      <TextField
        aria-label={t('terminal.find')}
        placeholder={t('terminal.findPlaceholder')}
        value={query}
        inputRef={input}
        leading={<Search />}
        className={styles.field}
        onChange={(value) => {
          setQuery(value);
          void run('next', value);
        }}
        onKeyDown={(event) => {
          if (event.key === 'Enter') void run(event.shiftKey ? 'previous' : 'next');
          if (event.key === 'Escape') close();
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
        onPress={() => void run('previous')}
        isDisabled={!query}
      />
      <IconButton
        size="small"
        label={t('terminal.findNext')}
        shortcut={SHORTCUTS.findNext.display}
        icon={<ChevronDown />}
        onPress={() => void run('next')}
        isDisabled={!query}
      />
      <IconButton size="small" label={t('terminal.closeFind')} icon={<X />} onPress={close} />
    </search>
  );
}
