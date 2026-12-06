import { CircleCheck, CircleX, RotateCw } from 'lucide-react';
import { type ReactNode, useCallback, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewDashboard, CrewDashboardStatus, CrewProject } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useNow } from '@/lib/useFormat';
import { IconButton } from '@/ui/IconButton';
import { DashboardCommandSheet } from '../project/workflow/DashboardCommandSheet';
import { useScrollEdges } from '../ui/scrollEdges';
import { useWhen } from '../useWhen';
import { DashboardProblems } from './DashboardProblems';
import { localDay } from './dashboardModel';
import styles from './GoalDashboard.module.css';
import { MetricTile } from './MetricTile';
import { useCrewDashboard, useRefreshDashboard } from './useCrewDashboard';

const MINUTE = 60_000;

function StatusChip({ status }: { status: CrewDashboardStatus }) {
  const { t } = useTranslation();
  const Icon = status === 'green' ? CircleCheck : CircleX;
  return (
    <span className={styles.status} data-tone={status}>
      <Icon aria-hidden="true" />
      {t(`crew.dashboard.status.${status}`)}
    </span>
  );
}

function Band({ dashboard, onEdit }: { dashboard: CrewDashboard; onEdit: () => void }) {
  const { t } = useTranslation();
  const when = useWhen();
  const today = localDay(useNow(MINUTE));
  const { refresh, isPending } = useRefreshDashboard(dashboard.project);
  const edges = useScrollEdges('x');
  const tiles = useCallback((element: HTMLUListElement | null) => edges(element), [edges]);
  const { metrics, problems, status, readAt } = dashboard;
  const isChecking = dashboard.isChecking === true || isPending;
  const hasProblems = problems.length > 0;
  let body: ReactNode = null;
  if (metrics.length > 0) {
    body = (
      <ul ref={tiles} className={styles.tiles}>
        {metrics.map((metric) => (
          <li key={metric.key} className={styles.item}>
            <MetricTile metric={metric} today={today} readAt={readAt} />
          </li>
        ))}
      </ul>
    );
  } else if (hasProblems) {
    body = (
      <div className={styles.alone}>
        <DashboardProblems dashboard={dashboard} isAlone onEdit={onEdit} />
      </div>
    );
  } else if (!status) {
    body = <p className={styles.empty}>{t('crew.dashboard.noReading')}</p>;
  }
  return (
    <section className={styles.band} aria-label={t('crew.dashboard.label')}>
      {status && <StatusChip status={status} />}
      {body}
      <div className={styles.end}>
        {metrics.length > 0 && hasProblems && (
          <DashboardProblems dashboard={dashboard} isAlone={false} onEdit={onEdit} />
        )}
        {(isChecking || readAt) && (
          <span className={styles.when}>
            {isChecking
              ? t('crew.dashboard.checking')
              : readAt && t('crew.dashboard.readAt', { time: when.clock(readAt) })}
          </span>
        )}
        <IconButton
          label={t('crew.dashboard.refresh')}
          icon={<RotateCw />}
          size="small"
          isPending={isChecking}
          className={styles.refresh}
          onPress={refresh}
        />
      </div>
    </section>
  );
}

/**
 * The project's numbers under a goal's head, as its dashboard command printed them last: its
 * status, each number with its change since yesterday and its trend, and when they were read.
 * Nothing shows while the project has no command.
 */
export function GoalDashboard({ project }: { project: CrewProject }) {
  const dashboard = useCrewDashboard(project.id);
  const [isEditing, setEditing] = useState(false);
  return (
    <>
      <Collapse isOpen={dashboard?.hasCommand === true}>
        {dashboard && <Band dashboard={dashboard} onEdit={() => setEditing(true)} />}
      </Collapse>
      {isEditing && <DashboardCommandSheet project={project} isOpen onOpenChange={setEditing} />}
    </>
  );
}
