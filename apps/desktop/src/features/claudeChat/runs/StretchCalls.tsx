import { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { TitleOfTask } from '../crew/crewWords';
import { useOpenOnFind } from '../find/findReveal';
import { ThinkingRow } from '../ThinkingRow';
import { ToolRow } from '../tools/ToolRow';
import styles from './StretchLine.module.css';
import type { Stretch, ToolEntry } from './stretches';
import { innerTitle } from './stretchWords';

/** An open line draws this many of its last calls; the ones before come on a press. */
const SHOWN_CALLS = 30;

/** A call asked for by a press on the line: it opens with it. New for every press. */
export interface AskedCall {
  id: string;
  serial: number;
}

/** The calls of an open line, each opening to what it gave back, as a call by itself does. */
export function StretchCalls({
  stretch,
  asked,
  readAlone,
  titleOf,
}: {
  stretch: Stretch;
  asked: AskedCall | null;
  readAlone: string | null;
  titleOf: TitleOfTask;
}) {
  const { t } = useTranslation();
  const { entries, tools, family } = stretch;
  // Told by one thing they share, they are told apart by their place, not by one more picture.
  const isNumbered = family !== 'look' && family !== 'crew';
  // Settled as the line opens: more calls only add below, and none goes from under who reads it.
  const [from, setFrom] = useState(() => tools.at(-SHOWN_CALLS)?.id ?? null);
  const isFirst = (entry: ToolEntry) => entry.id === from;
  const hidden = Math.max(0, entries.findIndex(isFirst));
  const early = useMemo(() => entries.slice(0, hidden).map((entry) => entry.id), [entries, hidden]);
  const showAll = () => setFrom(null);
  useOpenOnFind(showAll, early);
  if (hidden > 0 && asked && early.includes(asked.id)) showAll();
  const box = useRef<HTMLDivElement>(null);
  const serial = asked?.serial ?? 0;
  useEffect(() => {
    if (serial === 0) return;
    // The keyboard goes where the press led, and the call comes into view if it is not.
    const row = box.current?.querySelector<HTMLElement>('[data-asked] button');
    row?.focus({ preventScroll: true });
    row?.scrollIntoView({ block: 'nearest' });
  }, [serial]);
  return (
    <div ref={box} className={styles.calls}>
      {hidden > 0 && (
        <button type="button" className={styles.earlier} onClick={showAll}>
          {t('chat.runs.earlier', { count: tools.findIndex(isFirst) })}
        </button>
      )}
      {entries.slice(hidden).map((entry) => {
        if (entry.kind === 'thinking') {
          return <ThinkingRow key={entry.id} itemId={entry.id} text={entry.text} />;
        }
        const isAsked = asked?.id === entry.id;
        const at = tools.indexOf(entry);
        return (
          <div key={isAsked ? `${entry.id} ${serial}` : entry.id} data-asked={isAsked || undefined}>
            <ToolRow
              item={entry}
              title={innerTitle(stretch, at, t, titleOf)}
              mark={isNumbered ? <span className={styles.nth}>{at + 1}</span> : undefined}
              isInitiallyOpen={isAsked || readAlone === entry.id}
            />
          </div>
        );
      })}
    </div>
  );
}
