import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { mergeNote } from '@/features/claudeChat/crew/mergeNote';
import { useCrewOldWorktrees } from '@/ipc/crewQueries';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewOldWorktrees } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { WithOriginal } from '../ui/WithOriginal';
import { useRefusal } from '../useRefusal';
import styles from './OldWorktrees.module.css';

/**
 * The work folders tasks of before the rewrite left, with why one stayed; cleaned up only once
 * the person says so here, knowing what stays and what goes.
 */
export function OldWorktreesSheet({ project, ...props }: ModalProps & { project: string }) {
  const { t } = useTranslation();
  const client = useQueryClient();
  const refuse = useRefusal();
  const { data } = useCrewOldWorktrees(project);
  const clean = useDaemonMutation('crew.cleanOldWorktrees', {
    onSuccess: (now) =>
      client.setQueryData<CrewOldWorktrees>(queryKeys.crewOldWorktrees(project), now),
  });
  const tasks = data?.tasks ?? [];
  const isAgreed = data?.isAgreed ?? false;
  const more = (data?.total ?? 0) - tasks.length;
  return (
    <Sheet
      {...props}
      size="medium"
      title={t('crew.old.title')}
      description={t('crew.old.about')}
      footer={(close) => (
        <>
          <Button onPress={close}>{t('common.close')}</Button>
          {tasks.length > 0 && (!isAgreed || tasks.some((task) => task.kept)) && (
            <Button
              variant="primary"
              isPending={clean.isPending}
              onPress={() => clean.mutate({ project }, { onError: refuse })}
            >
              {t(isAgreed ? 'crew.old.again' : 'crew.old.clean')}
            </Button>
          )}
        </>
      )}
    >
      <p className={styles.status} role="status">
        {tasks.length === 0
          ? t('crew.old.none')
          : t(isAgreed ? 'crew.old.agreed' : 'crew.old.ask', { count: data?.total ?? 0 })}
      </p>
      {tasks.length > 0 && (
        <ul className={styles.list} aria-label={t('crew.old.title')}>
          {tasks.map((task) => (
            <li key={task.task} className={styles.item}>
              <span className={styles.title}>{task.title}</span>
              <span className={styles.folder}>{task.folder}</span>
              {task.kept && (
                <span className={styles.kept}>
                  <WithOriginal words={mergeNote(task.kept, t)} original={task.kept}>
                    {(reason) => t('crew.old.kept', { reason })}
                  </WithOriginal>
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
      {more > 0 && <p className={styles.status}>{t('crew.old.more', { count: more })}</p>}
    </Sheet>
  );
}
