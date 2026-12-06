import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { rowLine, type WordContext } from '../model/taskWords';
import { useWordContext } from '../useWordContext';
import { FactRow, MoreList, SectionTitle } from './FactSection';
import styles from './Handover.module.css';
import { type TaskGroup, tasksByGroup } from './handoverModel';

function Group({
  group,
  context,
  onOpen,
}: {
  group: TaskGroup;
  context: WordContext;
  onOpen: (task: string) => void;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  return (
    <div className={styles.group} data-tone={group.tone}>
      <h4 id={titleId} className={styles.groupTitle}>
        <span className={styles.dot} aria-hidden="true" />
        {t(`crewRail.groups.${group.id}`)}
        <span className={styles.groupCount}>{group.tasks.length}</span>
      </h4>
      <MoreList items={group.tasks} keyOf={(task) => task.id} labelledBy={titleId}>
        {(task) => {
          const line = rowLine(task, context, t);
          return (
            <FactRow
              main={task.title}
              sub={line.text}
              tone={line.tone}
              hint={line.detail}
              side={task.memberName}
              onPress={() => onOpen(task.id)}
            />
          );
        }}
      </MoreList>
    </div>
  );
}

/** The goal's open tasks by how they stand, each with what it does or waits for; each opens. */
export function HandoverTasks({
  project,
  tasks,
  onOpen,
}: {
  project: CrewProject;
  tasks: readonly CrewTask[];
  onOpen: (task: string) => void;
}) {
  const { t } = useTranslation();
  const context = useWordContext(project);
  const titleId = useId();
  const groups = tasksByGroup(tasks);
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <SectionTitle id={titleId} count={tasks.length}>
        {t('crewPanels.handover.sections.tasks')}
      </SectionTitle>
      {groups.length === 0 ? (
        <p className={styles.none}>{t('crewPanels.handover.none.tasks')}</p>
      ) : (
        <div className={styles.groups}>
          {groups.map((group) => (
            <Group key={group.id} group={group} context={context} onOpen={onOpen} />
          ))}
        </div>
      )}
    </section>
  );
}
