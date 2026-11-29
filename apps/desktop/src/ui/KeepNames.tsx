import { Fragment } from 'react';
import styles from './KeepNames.module.css';

/** A name a sentence quotes: 「設定 › 進階」, “设置 › 高级”, “New conversation engine (beta)”. */
const QUOTED = /(「[^」]+」|“[^”]+”)/;

/** The parts of `text`, each quoted name a part of its own. */
export function splitNames(text: string): { text: string; isName: boolean }[] {
  return text
    .split(QUOTED)
    .filter((part) => part.length > 0)
    .map((part) => ({ text: part, isName: QUOTED.test(part) }));
}

/**
 * A sentence that wraps as any paragraph does, but never inside a name it quotes, so that
 * 「新版對話引擎（測試中）」 stays on one line. The words around a name still break where they
 * would.
 */
export function KeepNames({ text }: { text: string }) {
  return (
    <>
      {splitNames(text).map((part, index) =>
        part.isName ? (
          // biome-ignore lint/suspicious/noArrayIndexKey: the parts of one fixed sentence
          <span key={index} className={styles.name}>
            {part.text}
          </span>
        ) : (
          // biome-ignore lint/suspicious/noArrayIndexKey: the parts of one fixed sentence
          <Fragment key={index}>{part.text}</Fragment>
        ),
      )}
    </>
  );
}

/** What goes between two sentences: a space after `.`, `?` or `!`, none after `。` and the like. */
function gapAfter(sentence: string): string {
  return /[.!?]$/.test(sentence) ? ' ' : '';
}

/** Sentences as one paragraph's text, as [`Sentences`] draws them. */
export function joinSentences(lines: readonly string[]): string {
  return lines
    .map((line, index) => (index > 0 ? gapAfter(lines[index - 1] ?? '') : '') + line)
    .join('');
}

/** Sentences as one paragraph, each keeping its quoted names whole. */
export function Sentences({ lines }: { lines: readonly string[] }) {
  return (
    <>
      {lines.map((line, index) => (
        <Fragment key={line}>
          {index > 0 && gapAfter(lines[index - 1] ?? '')}
          <KeepNames text={line} />
        </Fragment>
      ))}
    </>
  );
}
