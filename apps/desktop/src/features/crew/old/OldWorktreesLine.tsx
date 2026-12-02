import { FolderClock } from 'lucide-react';
import { useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewOldWorktrees } from '@/ipc/crewQueries';
import { classNames } from '@/ui/classNames';
import styles from './OldWorktrees.module.css';
import { OldWorktreesSheet } from './OldWorktreesSheet';

/** One quiet line while tasks of before the rewrite still have their work folders. */
export function OldWorktreesLine({ project, className }: { project: string; className?: string }) {
  const { t } = useTranslation();
  const { data } = useCrewOldWorktrees(project);
  const [isOpen, setOpen] = useState(false);
  const total = data?.total ?? 0;
  // The sheet stays until it is closed, also once the last one went.
  if (total === 0 && !isOpen) return null;
  return (
    <div className={classNames(styles.line, className)}>
      <FolderClock className={styles.icon} aria-hidden="true" />
      <span className={styles.words}>{t('crew.old.line', { count: total })}</span>
      <Button className={styles.view} onPress={() => setOpen(true)}>
        {t('crew.old.view')}
      </Button>
      <OldWorktreesSheet project={project} isOpen={isOpen} onOpenChange={setOpen} />
    </div>
  );
}
