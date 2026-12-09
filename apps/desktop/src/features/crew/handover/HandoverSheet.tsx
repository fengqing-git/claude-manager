import { Handshake } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useCrewHandover } from '@/ipc/crewOpsQueries';
import type { CrewGoal, CrewProject } from '@/ipc/types';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import { useNow } from '@/lib/useFormat';
import { EmptyState } from '@/ui/EmptyState';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { LoadProblem } from '../ui/LoadProblem';
import { useCrewNav } from '../useCrewNav';
import { useWhen } from '../useWhen';
import styles from './Handover.module.css';
import { HandoverFacts } from './HandoverFacts';
import { HandoverNotes } from './HandoverNotes';
import { HandoverTasks } from './HandoverTasks';
import { isQuiet } from './handoverModel';
import { PlannedSwitch } from './PlannedSwitch';

/**
 * 交接頁: what a new lead conversation of the goal starts from (docs/crew.md〈駕駛員對話〉): a switch
 * planned ahead, the notes its leads left, its open tasks and how the rest of it stands. Read
 * again every half minute while it is open.
 */
export function HandoverSheet({
  project,
  goal,
  ...props
}: ModalProps & { project: CrewProject; goal: CrewGoal }) {
  const { t } = useTranslation();
  const go = useCrewNav();
  const when = useWhen();
  const now = useNow(30_000, props.isOpen);
  const query = useCrewHandover(goal.id, props.isOpen);
  const page = query.data;
  const title = goal.title || t('crew.goals.untitled');
  const wrapper = wrapperIn(t('crewPanels.handover.about', { title: '' }));
  const open = (task: string) => {
    props.onOpenChange(false);
    go({ tab: 'chat', goal: goal.id, task });
  };
  return (
    <Sheet
      {...props}
      size="medium"
      title={t('crewPanels.handover.title')}
      description={t('crewPanels.handover.about', { title: nestQuotes(title, wrapper) })}
    >
      {query.error && !page ? (
        <LoadProblem
          error={query.error}
          title={t('crewPanels.handover.unread')}
          onRetry={() => void query.refetch()}
          isCompact
        />
      ) : !page ? (
        <div className={styles.loading}>
          <Spinner label={t('common.loading')} />
        </div>
      ) : isQuiet(page) ? (
        <EmptyState
          headingLevel={3}
          icon={<Handshake />}
          title={t('crewPanels.handover.empty')}
          description={t('crewPanels.handover.emptyAbout')}
        />
      ) : (
        <div className={styles.page}>
          {page.planned && <PlannedSwitch plan={page.planned} />}
          <HandoverNotes notes={page.notes} now={now} />
          <HandoverTasks project={project} tasks={page.tasks} onOpen={open} />
          <HandoverFacts page={page} now={now} onOpen={open} />
          <p className={styles.at}>{t('crewPanels.handover.at', { time: when.clock(page.at) })}</p>
        </div>
      )}
    </Sheet>
  );
}
