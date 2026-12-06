import { TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import { Button as AriaButton, DialogTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewDashboard } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Popover } from '@/ui/Popover';
import { useWhen } from '../useWhen';
import { isStale, problemWords } from './dashboardModel';
import styles from './GoalDashboard.module.css';

/**
 * What went wrong the last time the command ran: a count beside the numbers, or the first
 * problem itself when nothing could be shown. Pressed, every problem, and a way to the command.
 */
export function DashboardProblems({
  dashboard,
  isAlone,
  onEdit,
}: {
  dashboard: CrewDashboard;
  /** No number is shown: the first problem takes their place. */
  isAlone: boolean;
  onEdit: () => void;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const [isOpen, setOpen] = useState(false);
  const words = dashboard.problems.map((problem) => problemWords(problem, t));
  const { readAt, checkedAt } = dashboard;
  const title = t('crew.dashboard.problemsTitle');
  return (
    <DialogTrigger isOpen={isOpen} onOpenChange={setOpen}>
      <AriaButton className={styles.problems} data-alone={isAlone || undefined}>
        <TriangleAlert aria-hidden="true" />
        <span className={styles.problemsWords}>
          {isAlone ? words[0]?.text : t('crew.dashboard.problems', { count: words.length })}
        </span>
      </AriaButton>
      <Popover
        placement="bottom end"
        className={styles.problemsPopover}
        aria-label={title}
        data-crew-glass=""
      >
        <div className={styles.problemsBody}>
          <h3 className={styles.problemsTitle}>{title}</h3>
          {readAt && checkedAt && isStale(dashboard) && (
            <p className={styles.stale}>
              {t('crew.dashboard.stale', {
                checked: when.clock(checkedAt),
                read: when.clock(readAt),
              })}
            </p>
          )}
          <ul className={styles.problemList}>
            {words.map((each, index) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: each reading replaces the whole list
              <li key={index}>
                <p className={styles.problemText}>{each.text}</p>
                {each.detail && <p className={styles.problemDetail}>{each.detail}</p>}
              </li>
            ))}
          </ul>
          <Button
            size="small"
            aria-haspopup="dialog"
            className={styles.editCommand}
            onPress={() => {
              setOpen(false);
              onEdit();
            }}
          >
            {t('crew.dashboard.editCommand')}
          </Button>
        </div>
      </Popover>
    </DialogTrigger>
  );
}
