import { Fragment } from 'react';
import styles from './AnsiText.module.css';
import type { AnsiLine, AnsiRun } from './ansi';
import { useOutputPalette } from './useOutputPalette';

function Run({ run }: { run: AnsiRun }) {
  const { style } = run;
  const isPlain =
    style.fg === null &&
    style.bg === null &&
    !style.isBold &&
    !style.isDim &&
    !style.isItalic &&
    !style.isUnderline;
  if (isPlain) return run.text;
  return (
    <span
      data-fg={style.fg ?? undefined}
      data-bg={style.bg ?? undefined}
      data-bold={style.isBold || undefined}
      data-dim={style.isDim || undefined}
      data-italic={style.isItalic || undefined}
      data-underline={style.isUnderline || undefined}
    >
      {run.text}
    </span>
  );
}

/** Lines a command wrote, in its colours. Text only: nothing in it is ever read as markup. */
export function AnsiText({ lines }: { lines: readonly AnsiLine[] }) {
  const palette = useOutputPalette();
  return (
    <code className={styles.text} style={palette}>
      {lines.map((line, row) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: lines of one fixed output.
        <Fragment key={row}>
          {row > 0 && '\n'}
          {line.map((run, index) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: runs of one fixed line.
            <Run key={index} run={run} />
          ))}
        </Fragment>
      ))}
    </code>
  );
}
