import { Check, Copy } from 'lucide-react';
import { type ReactNode, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { type CodeToken, codeTokens } from '../codeTokens';
import { ICON_SM } from '../kit/icons';
import styles from './CodeBlock.module.css';

const COPIED_MS = 1500;
/** Kinds that color a whole line: a diff's changes and hunks. */
const LINE_KINDS: ReadonlySet<string> = new Set(['inserted', 'deleted', 'hunk']);

function piece(token: CodeToken, key: number): ReactNode {
  return token.kind === 'plain' ? (
    token.text
  ) : (
    <span key={key} className={styles[token.kind]}>
      {token.text}
    </span>
  );
}

function splitLines(tokens: readonly CodeToken[]): CodeToken[][] {
  const lines: CodeToken[][] = [[]];
  for (const token of tokens) {
    token.text.split('\n').forEach((text, index) => {
      if (index > 0) lines.push([]);
      if (text !== '') lines[lines.length - 1]?.push({ kind: token.kind, text });
    });
  }
  return lines;
}

/** A diff, one block per line so a change's tint runs the full width. */
function DiffLines({ tokens }: { tokens: readonly CodeToken[] }) {
  return splitLines(tokens).map((line, index) => {
    const kind: string | undefined = line[0]?.kind;
    const text = line.map((token) => token.text).join('');
    const isChange = kind === 'inserted' || kind === 'deleted';
    return (
      // biome-ignore lint/suspicious/noArrayIndexKey: lines of one fixed text.
      <span key={index} className={styles.line} data-kind={kind}>
        {isChange ? (
          <>
            <span className={styles.mark}>{text.charAt(0)}</span>
            {text.slice(1)}
          </>
        ) : (
          line.map(piece)
        )}
      </span>
    );
  });
}

export function CodeBlock({
  language,
  text,
  onCopy,
}: {
  language: string;
  text: string;
  onCopy?: (text: string) => void;
}) {
  const { t } = useTranslation();
  const [isCopied, setIsCopied] = useState(false);
  const tokens = useMemo(() => codeTokens(text, language), [text, language]);
  const isDiff = tokens.some((token) => LINE_KINDS.has(token.kind));
  useEffect(() => {
    if (!isCopied) return;
    const timer = window.setTimeout(() => setIsCopied(false), COPIED_MS);
    return () => window.clearTimeout(timer);
  }, [isCopied]);
  return (
    <div className={styles.block} data-copied={isCopied || undefined}>
      <pre className={styles.code} data-lines={isDiff || undefined}>
        <code>{isDiff ? <DiffLines tokens={tokens} /> : tokens.map(piece)}</code>
      </pre>
      {onCopy && (
        <button
          type="button"
          className={styles.copy}
          aria-label={isCopied ? t('common.copied') : t('common.copy')}
          onClick={() => {
            onCopy(text);
            setIsCopied(true);
          }}
        >
          {isCopied ? <Check {...ICON_SM} /> : <Copy {...ICON_SM} />}
        </button>
      )}
    </div>
  );
}
