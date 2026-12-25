import { type CSSProperties, Fragment, type ReactNode, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import styles from './DiffView.module.css';
import { useOpenOnFind } from './find/findReveal';
import { GivenText } from './permission/GivenText';
import type { InputDiff } from './toolActivity';
import {
  type DiffEntry,
  type DiffRow,
  type FileDiff,
  foldDiff,
  inputFileDiff,
} from './tools/diffModel';
import { ExpandButton } from './tools/ExpandButton';
import { ScrollBox } from './tools/ScrollBox';

const MARKS = { add: '+', del: '-', same: ' ', note: ' ' } as const;

export function DiffChip({ added, removed }: { added: number; removed: number }) {
  return (
    <span className={styles.chip}>
      {added > 0 && <span className={styles.chipAdd}>{`+${added}`}</span>}
      {removed > 0 && <span className={styles.chipDel}>{`−${removed}`}</span>}
    </span>
  );
}

function digitsOf(entries: readonly DiffEntry[]): number {
  let largest = 0;
  for (const entry of entries) {
    if (entry.kind === 'break') continue;
    largest = Math.max(largest, entry.oldNumber ?? 0, entry.newNumber ?? 0);
  }
  return Math.max(2, String(largest).length);
}

/** The mark, then the text; a wrapped line goes on under the text, not under the mark. */
function Code({ row, isGiven }: { row: DiffRow; isGiven: boolean }) {
  return (
    <span className={styles.codeLine}>
      <span className={styles.mark}>{MARKS[row.kind]}</span>
      <span className={styles.text}>{isGiven ? <GivenText text={row.text} /> : row.text}</span>
    </span>
  );
}

/** What a numbered change may hang on its lines, such as comments (features/crew/changes). */
export interface DiffNotes {
  /** Names the column before the numbers, for screen readers. */
  label: string;
  lead: (row: DiffRow) => ReactNode;
  /** Under a line; nothing when there is nothing to show. */
  below: (row: DiffRow) => ReactNode;
}

/** One line per row, the old and the new number in two columns named once for screen readers. */
function NumberedRows({
  entries,
  fold,
  digits,
  notes,
  isGiven,
}: {
  entries: readonly DiffEntry[];
  fold: { at: number; node: ReactNode } | null;
  digits: number;
  notes: DiffNotes | undefined;
  isGiven: boolean;
}) {
  const { t } = useTranslation();
  const columns = notes ? 4 : 3;
  return (
    <table className={styles.table} style={{ '--digits': digits } as CSSProperties}>
      <colgroup>
        {notes && <col className={styles.leadColumn} />}
        <col className={styles.numberColumn} />
        <col className={styles.numberColumn} />
        <col />
      </colgroup>
      <thead className={styles.columns}>
        <tr>
          {notes && (
            <th scope="col">
              <span className="visually-hidden">{notes.label}</span>
            </th>
          )}
          <th scope="col">
            <span className="visually-hidden">{t('chat.toolView.lineOld')}</span>
          </th>
          <th scope="col">
            <span className="visually-hidden">{t('chat.toolView.lineNew')}</span>
          </th>
          <td />
        </tr>
      </thead>
      <tbody>
        {entries.map((entry, index) => {
          let rows: ReactNode;
          if (entry.kind === 'break') {
            rows = (
              <tr className={styles.break}>
                <td colSpan={columns}>
                  <span aria-hidden="true">⋯</span>
                </td>
              </tr>
            );
          } else {
            const under = notes?.below(entry);
            rows = (
              <>
                <tr className={styles.line} data-kind={entry.kind}>
                  {notes && <td className={styles.lead}>{notes.lead(entry)}</td>}
                  <td className={styles.number}>{entry.oldNumber ?? ''}</td>
                  <td className={styles.number}>{entry.newNumber ?? ''}</td>
                  <td className={styles.code}>
                    <Code row={entry} isGiven={isGiven} />
                  </td>
                </tr>
                {under && (
                  <tr className={styles.below}>
                    <td colSpan={columns}>{under}</td>
                  </tr>
                )}
              </>
            );
          }
          // biome-ignore lint/suspicious/noArrayIndexKey: rows of one fixed change.
          const row = <Fragment key={index}>{rows}</Fragment>;
          return fold && index === fold.at ? [fold.node, row] : row;
        })}
        {fold && fold.at >= entries.length && fold.node}
      </tbody>
    </table>
  );
}

/** A change read from what the call asked for: no numbers, since its place in the file is unknown. */
function PlainRows({
  entries,
  fold,
  isGiven,
}: {
  entries: readonly DiffEntry[];
  fold: { at: number; node: ReactNode } | null;
  isGiven: boolean;
}) {
  return (
    <div className={styles.plain}>
      {entries.map((entry, index) => {
        const row =
          entry.kind === 'break' ? (
            // biome-ignore lint/suspicious/noArrayIndexKey: rows of one fixed change.
            <div key={index} className={styles.break}>
              <span aria-hidden="true">⋯</span>
            </div>
          ) : (
            // biome-ignore lint/suspicious/noArrayIndexKey: rows of one fixed change.
            <div key={index} className={styles.line} data-kind={entry.kind}>
              <Code row={entry} isGiven={isGiven} />
            </div>
          );
        return fold && index === fold.at ? [fold.node, row] : row;
      })}
      {fold && fold.at >= entries.length && fold.node}
    </div>
  );
}

/**
 * A change to one file. `whole` (cards) draws every line and leaves scrolling to its frame; `row`
 * (a tool row) folds the middle of a long change and scrolls past 320px. `isBare` leaves the
 * frame and its head to the caller; `notes` go with a change whose line numbers are known.
 * `isGiven` is for one the person is asked to let through: it is drawn as what a call was given,
 * and whoever asks says above it that it is for each place in the file. `isOverwriting` is for one
 * that gives all the file will hold: nobody knows how many lines that takes out of it.
 */
export function DiffView({
  diff,
  layout = 'whole',
  labelledBy,
  isBare = false,
  notes,
  isGiven = false,
  isOverwriting = false,
}: {
  diff: InputDiff | FileDiff;
  layout?: 'whole' | 'row';
  labelledBy?: string;
  isBare?: boolean;
  notes?: DiffNotes;
  isGiven?: boolean;
  isOverwriting?: boolean;
}) {
  const { t } = useTranslation();
  const [isUnfolded, setIsUnfolded] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useOpenOnFind(() => setIsUnfolded(true));
  const file = useMemo(() => ('entries' in diff ? diff : inputFileDiff(diff)), [diff]);
  const folded = useMemo(
    () => (layout === 'row' && !isUnfolded ? foldDiff(file.entries) : null),
    [file, layout, isUnfolded],
  );
  const entries = useMemo(
    () => (folded ? [...folded.head, ...folded.tail] : file.entries),
    [file, folded],
  );
  const fold = folded && {
    at: folded.head.length,
    node: (
      <FoldRow
        key="fold"
        isTable={file.hasNumbers}
        label={t('chat.toolView.diffExpand', { count: folded.hidden })}
        onPress={() => {
          setIsUnfolded(true);
          box.current?.focus({ preventScroll: true });
        }}
      />
    ),
  };
  const drawn = { entries, fold, isGiven };
  const rows = file.hasNumbers ? (
    <NumberedRows {...drawn} digits={digitsOf(file.entries)} notes={notes} />
  ) : (
    <PlainRows {...drawn} />
  );
  return (
    <figure className={styles.diff} data-layout={layout} data-bare={isBare || undefined}>
      {!isBare && (file.path || file.isNewFile || layout === 'whole') && (
        <figcaption className={styles.head}>
          {file.path && (
            <span className={styles.path} title={file.path}>
              {isGiven ? <GivenText text={file.path} /> : <bdi>{file.path}</bdi>}
            </span>
          )}
          {file.isNewFile && <span className={styles.badge}>{t('chat.toolView.newFile')}</span>}
          {file.isEverywhere && !isGiven && (
            <span className={styles.badge}>{t('chat.toolView.everywhere')}</span>
          )}
          {layout === 'whole' && file.stats && (
            <span className={styles.stats}>
              <span className={styles.plus}>{`+${file.stats.added}`}</span>
              {!isOverwriting && <span className={styles.minus}>{` −${file.stats.removed}`}</span>}
            </span>
          )}
        </figcaption>
      )}
      {layout === 'row' ? (
        <ScrollBox boxRef={box} look="bare" labelledBy={labelledBy} content={entries}>
          {rows}
        </ScrollBox>
      ) : (
        <div className={styles.body}>{rows}</div>
      )}
      {file.cutLines > 0 && (
        <div className={styles.cut}>{t('chat.diffMore', { count: file.cutLines })}</div>
      )}
    </figure>
  );
}

function FoldRow({
  isTable,
  label,
  onPress,
}: {
  isTable: boolean;
  label: string;
  onPress: () => void;
}) {
  const button = <ExpandButton isInline label={label} onPress={onPress} />;
  return isTable ? (
    <tr className={styles.fold}>
      <td colSpan={3}>{button}</td>
    </tr>
  ) : (
    <div className={styles.fold}>{button}</div>
  );
}
