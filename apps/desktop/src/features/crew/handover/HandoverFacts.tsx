import { useTranslation } from 'react-i18next';
import type { CrewHandover, CrewWatch } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { oneLine } from '../model/taskWords';
import { conditionWords } from '../model/waitDetails';
import { useWhen } from '../useWhen';
import { FactRow, FactSection } from './FactSection';

/**
 * How the goal stands beside its tasks: what waits for the person, what its lead waits for, the
 * jobs that run, and what was answered and merged today.
 */
export function HandoverFacts({
  page,
  now,
  onOpen,
}: {
  page: CrewHandover;
  now: number;
  onOpen: (task: string) => void;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const format = useFormat();
  const titles = new Map(page.tasks.map((task) => [task.id, task.title]));
  const due = (watch: CrewWatch) =>
    watch.condition.kind === 'time'
      ? format.relative(watch.condition.at, now)
      : t('crewPanels.handover.until', { time: when.clock(watch.deadline) });
  return (
    <>
      <FactSection
        title={t('crewPanels.handover.sections.asks')}
        none={t('crewPanels.handover.none.asks')}
        items={page.asks}
        keyOf={(ask) => ask.id}
        isUrgent
      >
        {(ask) => (
          <FactRow
            main={ask.text}
            isWrapped
            sub={t(ask.kind === 'question' ? 'crewPanels.inbox.ask' : 'crewPanels.inbox.report')}
            side={when.ago(ask.at, now)}
          />
        )}
      </FactSection>
      <FactSection
        title={t('crewPanels.handover.sections.watches')}
        none={t('crewPanels.handover.none.watches')}
        items={page.watches}
        keyOf={(watch) => watch.id}
      >
        {(watch) => (
          <FactRow
            main={conditionWords(watch.condition, when.clock, t)}
            sub={oneLine(watch.note) || undefined}
            side={due(watch)}
          />
        )}
      </FactSection>
      <FactSection
        title={t('crewPanels.handover.sections.jobs')}
        none={t('crewPanels.handover.none.jobs')}
        items={page.jobs}
        keyOf={(job) => job.id}
      >
        {(job) => (
          <FactRow
            main={job.command}
            isMono
            sub={
              job.task
                ? (titles.get(job.task) ?? t('crewPanels.jobs.aTask'))
                : t('crewPanels.jobs.lead')
            }
            side={format.duration(now - Date.parse(job.startedAt))}
          />
        )}
      </FactSection>
      <FactSection
        title={t('crewPanels.handover.sections.answered')}
        none={t('crewPanels.handover.none.answered')}
        items={page.answered}
        keyOf={(answer) => answer.id}
      >
        {(answer) => (
          <FactRow
            main={answer.text}
            sub={
              answer.answer === undefined
                ? t('crewPanels.handover.dismissed')
                : t('crewPanels.handover.answer', { answer: oneLine(answer.answer) })
            }
            side={when.clock(answer.at)}
          />
        )}
      </FactSection>
      <FactSection
        title={t('crewPanels.handover.sections.merged')}
        none={t('crewPanels.handover.none.merged')}
        items={page.merged}
        keyOf={(merge) => merge.task}
      >
        {(merge) => (
          <FactRow
            main={merge.title}
            sub={merge.memberName}
            side={when.clock(merge.at)}
            onPress={() => onOpen(merge.task)}
          />
        )}
      </FactSection>
    </>
  );
}
