import { useTranslation } from 'react-i18next';
import { formatElapsed, formatTokens } from './format';
import { DotsSpinner } from './kit/DotsSpinner';
import styles from './StatusLine.module.css';
import { useNow } from './useNow';

/** Says the turn is alive: how long, how many tokens, and what it is waiting on. */
export function StatusLine({
  startedAt,
  tokens,
  isAwaiting,
  isHidden,
  activity,
}: {
  startedAt: number | null;
  tokens: number;
  isAwaiting: boolean;
  /** A running call shows its own line; this row keeps its height so nothing jumps. */
  isHidden: boolean;
  /** What it is doing when it does not wait: thinking unless told otherwise. */
  activity?: string;
}) {
  const { t } = useTranslation();
  const now = useNow(!isHidden);
  if (isHidden) return <div className={styles.status} aria-hidden="true" />;
  const word = isAwaiting ? t('chat.statusAwaiting') : (activity ?? t('chat.statusThinking'));
  const parts = [
    startedAt ? formatElapsed(now - startedAt) : null,
    tokens > 0 ? t('chat.statusTokens', { count: formatTokens(tokens) }) : null,
    word,
  ];
  return (
    <div className={styles.status}>
      <DotsSpinner />
      <span className="visually-hidden" role="status">
        {word}
      </span>
      <span className={styles.text} aria-hidden="true">
        {parts.filter(Boolean).join(' · ')}
      </span>
    </div>
  );
}
