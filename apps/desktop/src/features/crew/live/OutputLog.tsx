import { useId, useLayoutEffect, useMemo, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { AnsiText } from '@/features/claudeChat/tools/AnsiText';
import { type AnsiLine, parseAnsi } from '@/features/claudeChat/tools/ansi';
import type { OutputChunk } from './liveModel';
import styles from './OutputLog.module.css';

/** Lines drawn at most; a longer log shows its end. */
const MAX_LINES = 2000;
/** How close to the end still counts as reading along. */
const FOLLOW_SLOP_PX = 24;

const parsed = new WeakMap<OutputChunk, AnsiLine[]>();

/** A chunk's lines, read once: chunks are the transcript's own items and never change. */
function linesOf(chunk: OutputChunk): AnsiLine[] {
  let lines = parsed.get(chunk);
  if (!lines) {
    lines = parseAnsi(chunk.text.replace(/\r?\n$/, ''));
    parsed.set(chunk, lines);
  }
  return lines;
}

interface Run {
  stream: OutputChunk['stream'];
  lines: AnsiLine[];
}

/** The chunks as runs of one stream each, cut to the last MAX_LINES lines. */
function runsOf(chunks: readonly OutputChunk[]): { runs: Run[]; hidden: number } {
  const runs: Run[] = [];
  let total = 0;
  for (let index = chunks.length - 1; index >= 0 && total < MAX_LINES; index -= 1) {
    const chunk = chunks[index];
    if (!chunk) continue;
    const lines = linesOf(chunk).slice(-(MAX_LINES - total));
    total += lines.length;
    const first = runs[0];
    if (first?.stream === chunk.stream) first.lines = [...lines, ...first.lines];
    else runs.unshift({ stream: chunk.stream, lines });
  }
  const all = chunks.reduce((sum, chunk) => sum + linesOf(chunk).length, 0);
  return { runs, hidden: all - total };
}

/**
 * What a program without structured output wrote, as a terminal shows it: one block of its own
 * height that keeps to the newest line unless the person scrolled up in it. Errors are tinted.
 */
export function OutputLog({ id, chunks }: { id: string; chunks: readonly OutputChunk[] }) {
  const { t } = useTranslation();
  const label = useId();
  const box = useRef<HTMLElement>(null);
  const isFollowing = useRef(true);
  const { runs, hidden } = useMemo(() => runsOf(chunks), [chunks]);
  const lineCount = runs.reduce((sum, run) => sum + run.lines.length, 0);

  // biome-ignore lint/correctness/useExhaustiveDependencies: new lines are what move the end.
  useLayoutEffect(() => {
    const element = box.current;
    if (element && isFollowing.current) element.scrollTop = element.scrollHeight;
  }, [lineCount, chunks]);

  return (
    <div className={styles.log} data-item-id={id}>
      <p id={label} className={styles.label}>
        {t('crewLive.output.label')}
      </p>
      <section
        ref={box}
        className={styles.box}
        aria-labelledby={label}
        // biome-ignore lint/a11y/noNoninteractiveTabindex: it scrolls, so the keyboard must reach it.
        tabIndex={0}
        onScroll={() => {
          const element = box.current;
          if (!element) return;
          isFollowing.current =
            element.scrollHeight - element.scrollTop - element.clientHeight <= FOLLOW_SLOP_PX;
        }}
      >
        {hidden > 0 && (
          <p className={styles.hidden}>{t('crewLive.output.hidden', { count: hidden })}</p>
        )}
        <pre className={styles.text}>
          {runs.map((run, index) => (
            <span
              // biome-ignore lint/suspicious/noArrayIndexKey: runs only grow at the end.
              key={index}
              className={styles.run}
              data-stream={run.stream}
            >
              {index > 0 && '\n'}
              <AnsiText lines={run.lines} />
            </span>
          ))}
        </pre>
      </section>
    </div>
  );
}
