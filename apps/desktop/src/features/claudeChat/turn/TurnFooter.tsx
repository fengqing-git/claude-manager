import type { TFunction } from 'i18next';
import { Fragment, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { type Format, useFormat } from '@/lib/useFormat';
import { MessageActions } from '../branch/MessageActions';
import type { ToolChild } from '../chatModel';
import { useChatStore } from '../chatStore';
import { formatElapsed, formatTokens } from '../format';
import { changedFiles, showsCost, type TurnSummaryItem } from '../turnSummary';
import styles from './TurnFooter.module.css';

const USD = new Intl.NumberFormat('en-US', {
  style: 'currency',
  currency: 'USD',
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
});
/** Below this a cost rounds to nothing, which reads as free. */
const HALF_CENT = 0.005;

export interface TurnPart {
  key: 'files' | 'time' | 'tokens' | 'cost';
  text: string;
  detail?: string;
}

/**
 * What a turn's line says, each part only when known: files changed, time, output tokens and,
 * for a session billed by usage, what it cost. A saved turn knows only its files.
 */
export function turnParts(
  summary: TurnSummaryItem | null,
  savedFiles: number,
  isBilledByUsage: boolean,
  t: TFunction,
  format: Pick<Format, 'number'>,
): readonly TurnPart[] {
  const parts: TurnPart[] = [];
  const files = summary ? summary.files : savedFiles;
  if (files > 0) parts.push({ key: 'files', text: t('chat.turn.files', { count: files }) });
  if (!summary) return parts;
  if (summary.durationMs !== null) {
    parts.push({ key: 'time', text: formatElapsed(summary.durationMs) });
  }
  const { tokens } = summary;
  if (tokens && tokens.output > 0) {
    // A count the status line kept has nothing but output in it; the plugin's has every kind.
    const isFull = tokens.input + tokens.cacheRead + tokens.cacheWrite > 0;
    parts.push({
      key: 'tokens',
      text: t('chat.statusTokens', { count: formatTokens(tokens.output) }),
      ...(isFull
        ? {
            detail: t('chat.turn.tokensDetail', {
              input: format.number(tokens.input),
              output: format.number(tokens.output),
              cacheRead: format.number(tokens.cacheRead),
              cacheWrite: format.number(tokens.cacheWrite),
            }),
          }
        : {}),
    });
  }
  const cost = summary.costUsd;
  if (isBilledByUsage && cost !== null && cost > 0) {
    parts.push({
      key: 'cost',
      text: cost < HALF_CENT ? t('chat.turn.costUnder') : USD.format(cost),
      detail: t('chat.turn.costDetail'),
    });
  }
  return parts;
}

/**
 * The line under a finished turn: what it came to in quiet text, a hairline, and the turn's
 * actions at the end, shown on hover or focus and always keeping their room.
 */
export function TurnFooter({
  tabId,
  summary,
  calls,
  replyText,
  replyItemId,
  onCopy,
}: {
  tabId: string;
  /** The row the turn ended with, when it ended live. */
  summary: TurnSummaryItem | null;
  /** The turn's calls, which a saved turn counts its files from. */
  calls: readonly ToolChild[];
  replyText: string;
  /** The turn's last item: going back or forking from here starts after it. */
  replyItemId: string;
  onCopy: (text: string) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const isBilledByUsage = useChatStore((state) => showsCost(state.chats[tabId]?.usage ?? null));
  const savedFiles = useMemo(() => (summary ? 0 : changedFiles(calls)), [summary, calls]);
  const parts = turnParts(summary, savedFiles, isBilledByUsage, t, format);
  const hasText = parts.length > 0;
  return (
    <div className={styles.footer} data-text={hasText || undefined}>
      {hasText && (
        <>
          <p className={styles.summary}>
            {parts.map((part, index) => (
              <Fragment key={part.key}>
                {index > 0 && ' · '}
                <span title={part.detail}>{part.text}</span>
              </Fragment>
            ))}
          </p>
          <span className={styles.rule} aria-hidden="true" />
        </>
      )}
      <MessageActions
        tabId={tabId}
        text={replyText}
        target={{ kind: 'reply', itemId: replyItemId }}
        className={styles.actions}
        menuPlacement={hasText ? 'bottom end' : 'bottom start'}
        onCopy={onCopy}
      />
    </div>
  );
}
