import type { TFunction } from 'i18next';
import { useTranslation } from 'react-i18next';
import { tightenPunctuation } from '@/lib/quotes';
import type { ToolItem } from '../chatModel';
import { ToolGroup } from '../ToolGroup';
import { TeamTabContext } from './useTaskLookup';
import { useTeamStepTitle } from './useTeamStepTitle';

const MAX_PHRASES = 3;

/**
 * The calls in their order, each said once with how often it came: a leader polling with
 * `wait` reads as one 「等待 T-0012，還沒有結果（4 次）」, not four lines.
 */
export function stepsSummary(titles: readonly string[], t: TFunction): string {
  const counts = new Map<string, number>();
  for (const title of titles) counts.set(title, (counts.get(title) ?? 0) + 1);
  const phrases = [...counts].map(([text, count]) =>
    count > 1 ? t('teamChat.step.repeated', { text, count }) : text,
  );
  const shown = phrases.slice(0, MAX_PHRASES).join(t('chat.tools.join'));
  const rest = phrases.length - MAX_PHRASES;
  return tightenPunctuation(rest > 0 ? `${shown}${t('chat.tools.more', { count: rest })}` : shown);
}

/**
 * Team calls other than handing tasks over: a quiet line, like any other tools, each naming its
 * task and what changed; opened, a call shows what it answered in the task list's own shapes.
 */
export function TeamSteps({ tabId, tools }: { tabId: string; tools: readonly ToolItem[] }) {
  const { t } = useTranslation();
  const title = useTeamStepTitle(tabId);
  const failed = tools.filter((tool) => tool.state === 'error').length;
  const summary = stepsSummary(
    tools.map((tool) => title(tool, false)),
    t,
  );
  return (
    <TeamTabContext.Provider value={tabId}>
      <ToolGroup
        entries={tools}
        tools={tools}
        titleOf={title}
        summary={failed > 0 ? `${summary}${t('chat.tools.failed', { count: failed })}` : summary}
      />
    </TeamTabContext.Provider>
  );
}
