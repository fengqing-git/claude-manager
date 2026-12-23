import { Check, CircleAlert, Clock3, type LucideIcon, Minus, X } from 'lucide-react';
import { useContext } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ToolChild } from '../chatModel';
import { ICON_XS } from '../kit/icons';
import { OutputBlock } from '../tools/OutputBlock';
import { openSubSession, useSessionTab } from './SessionRecord';
import styles from './SwitchResults.module.css';
import { type Came, cameOf, type SwitchedSession, switchedSessions } from './switchCall';
import { outcomeWords, reasonWords, switchNote } from './switchWords';
import { SwitchTab } from './useSwitchTitle';

const MARKS: Readonly<Record<Came, LucideIcon>> = {
  switched: Check,
  already: Check,
  waiting: Clock3,
  modelOnly: CircleAlert,
  failed: X,
  closed: Minus,
};

/** One sub-session: its name, a way to it while its tab is open, and what came of it. */
function Result({ row }: { row: SwitchedSession }) {
  const { t } = useTranslation();
  const tabId = useContext(SwitchTab);
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  const tab = useSessionTab(slot, row.id);
  const came = cameOf(row);
  const Mark = MARKS[came];
  const title = row.title.trim() || t('subSession.switch.untitled');
  const why = reasonWords(row, t);
  return (
    <li className={styles.row} data-came={came}>
      <span className={styles.mark}>
        <Mark {...ICON_XS} />
      </span>
      <span className={styles.name}>
        {tab ? (
          <Button
            className={styles.link}
            aria-label={t('subSession.record.openLabel', { title })}
            onPress={() => openSubSession(tab)}
          >
            {title}
          </Button>
        ) : (
          title
        )}
      </span>
      <span className={styles.outcome}>
        <span className={styles.word}>{outcomeWords(row, t)}</span>
        {why && <span> · {why}</span>}
      </span>
    </li>
  );
}

/**
 * Under the line of a switch of sub-sessions: what came of each, or in a sentence why nothing was
 * switched or nobody can tell. An answer in another form stands there as it is.
 */
export function SwitchResults({ item, labelledBy }: { item: ToolChild; labelledBy?: string }) {
  const { t } = useTranslation();
  const rows = switchedSessions(item);
  if (rows) {
    return (
      <div className={styles.results}>
        <ul className={styles.rows} aria-labelledby={labelledBy}>
          {rows.map((row, index) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: one fixed list; an id may come twice.
            <Result key={index} row={row} />
          ))}
        </ul>
      </div>
    );
  }
  if (item.state === 'running') {
    return <p className={styles.note}>{t('subSession.switch.pending')}</p>;
  }
  const note = switchNote(item, t);
  if (!note) return <OutputBlock text={item.output} labelledBy={labelledBy} />;
  return (
    <p
      className={styles.note}
      data-bad={note.isBad || undefined}
      role={note.isBad ? 'alert' : undefined}
    >
      {note.text}
    </p>
  );
}
