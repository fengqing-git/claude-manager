import type { TFunction } from 'i18next';
import { Handshake } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { tightenPunctuation } from '@/lib/quotes';
import { Spinner } from '@/ui/Spinner';
import type { ToolItem } from '../chatModel';
import styles from './CrewCallCard.module.css';
import { useTaskTitles } from './crewCalls';
import { crewStepTitle } from './crewWords';

const MAX_PHRASES = 3;

/** The calls in their order, each said once with how often it came: 「看了任務（4 次）」. */
function stepsSummary(titles: readonly string[], t: TFunction): string {
  const counts = new Map<string, number>();
  for (const title of titles) counts.set(title, (counts.get(title) ?? 0) + 1);
  const phrases = [...counts].map(([text, count]) =>
    count > 1 ? t('crew.call.repeated', { text, count }) : text,
  );
  const shown = phrases.slice(0, MAX_PHRASES).join(t('chat.tools.join'));
  const rest = phrases.length - MAX_PHRASES;
  return tightenPunctuation(rest > 0 ? `${shown}${t('chat.tools.more', { count: rest })}` : shown);
}

/** 駕駛員's smaller calls, side by side in one quiet line of plain words. */
export function CrewSteps({ tools }: { tools: readonly ToolItem[] }) {
  const { t } = useTranslation();
  const titleOf = useTaskTitles(tools);
  const isRunning = tools.some((tool) => tool.state === 'running');
  const words = stepsSummary(
    tools.map((tool) => crewStepTitle(tool, tool.state === 'running', t, titleOf)),
    t,
  );
  return (
    <div className={styles.steps} data-item-id={tools.map((tool) => tool.id).join(' ')}>
      {isRunning ? <Spinner size="small" /> : <Handshake aria-hidden="true" />}
      <span className={styles.stepWords}>{words}</span>
    </div>
  );
}
