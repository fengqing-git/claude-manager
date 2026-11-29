import { useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenOnFind } from '../find/findReveal';
import { ExpandButton } from './ExpandButton';
import { OutputBlock } from './OutputBlock';
import { ScrollBox } from './ScrollBox';
import styles from './SearchResults.module.css';
import { commonFolder, parseSearchResults, type SearchResults as Results } from './searchText';

export const SHOWN_ROWS = 20;

type Row =
  | { kind: 'file'; key: string; folder: string; name: string; path: string; count: number | null }
  | { kind: 'line'; key: string; number: number; text: string; isContext: boolean };

function rowsOf(results: Results): Row[] {
  const folder = commonFolder(results.files.map((file) => file.path));
  return results.files.flatMap((file): Row[] => {
    const rest = file.path.slice(folder.length);
    const cut = rest.lastIndexOf('/') + 1;
    return [
      {
        kind: 'file',
        key: file.path,
        folder: rest.slice(0, cut),
        name: rest.slice(cut),
        path: file.path,
        count: file.count,
      },
      ...file.lines.map(
        (line, index): Row => ({
          kind: 'line',
          key: `${file.path}\n${index}`,
          number: line.number,
          text: line.text,
          isContext: line.isContext,
        }),
      ),
    ];
  });
}

/** What Grep or Glob found, as files with their lines; text of another shape stays as it is. */
export function SearchResults({ text, labelledBy }: { text: string; labelledBy?: string }) {
  const { t } = useTranslation();
  const [isAll, setIsAll] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useOpenOnFind(() => setIsAll(true));
  const results = useMemo(() => parseSearchResults(text), [text]);
  const rows = useMemo(() => (results ? rowsOf(results) : []), [results]);
  const shown = useMemo(() => (isAll ? rows : rows.slice(0, SHOWN_ROWS)), [rows, isAll]);
  if (!results) return text.trim() ? <OutputBlock text={text} labelledBy={labelledBy} /> : null;
  const folder = commonFolder(results.files.map((file) => file.path));
  const hasLines = results.files.some((file) => file.lines.length > 0 || file.count !== null);
  const hidden = rows.length - shown.length;
  return (
    <div className={styles.results}>
      <p className={styles.summary}>
        <span className={styles.count}>
          {hasLines
            ? t('chat.toolView.matches', { files: results.files.length, lines: results.matchCount })
            : t('chat.toolView.files', { count: results.files.length })}
        </span>
        {folder && (
          <span className={styles.folder} title={folder}>
            <bdi>{folder}</bdi>
          </span>
        )}
      </p>
      <ScrollBox boxRef={box} labelledBy={labelledBy} content={shown}>
        <ul className={styles.list}>
          {shown.map((row) =>
            row.kind === 'file' ? (
              <li key={row.key} className={styles.file} title={row.path}>
                <span className={styles.fileName}>
                  {row.folder && <span className={styles.fileFolder}>{row.folder}</span>}
                  {row.name}
                </span>
                {row.count !== null && <span className={styles.fileCount}>{row.count}</span>}
              </li>
            ) : (
              <li
                key={row.key}
                className={styles.line}
                data-context={row.isContext || undefined}
                title={row.text}
              >
                <span className={styles.number}>{row.number}</span>
                <span className={styles.text}>{row.text}</span>
              </li>
            ),
          )}
        </ul>
      </ScrollBox>
      {hidden > 0 && (
        <ExpandButton
          label={t('chat.toolView.more', { count: hidden })}
          onPress={() => {
            setIsAll(true);
            box.current?.focus({ preventScroll: true });
          }}
        />
      )}
      {results.notes.map((note, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: remarks of one fixed result.
        <p key={index} className={styles.note}>
          {note}
        </p>
      ))}
    </div>
  );
}
