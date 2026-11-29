import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isPlanShown, PlanItems } from '@/features/claudeChat/PlanCard';
import { Caret } from '@/features/claudeChat/tasks/TaskCard';
import type { TeamTodo } from '@/ipc/types';
import styles from './LivePlan.module.css';

/** The step under way in its own words, else the next one to do. */
function currentStep(plan: readonly TeamTodo[]): string | null {
  const doing = plan.find((item) => item.status === 'in_progress');
  if (doing) return doing.activeForm?.trim() || doing.content;
  return plan.find((item) => item.status === 'pending')?.content ?? null;
}

/**
 * The helper's task list under its transcript, on one line that says how far it got and what it
 * is on; the whole list opens from it. Folded in a card, where the transcript needs the room.
 */
export function LivePlan({
  plan,
  isRunning,
  isCompact,
}: {
  plan: readonly TeamTodo[];
  isRunning: boolean;
  isCompact: boolean;
}) {
  const { t } = useTranslation();
  const list = useId();
  const [isOpen, setIsOpen] = useState(!isCompact);
  if (!isPlanShown(plan, isRunning)) return null;
  const done = plan.filter((item) => item.status === 'completed').length;
  const step = currentStep(plan);
  return (
    <section
      className={styles.plan}
      data-open={isOpen || undefined}
      data-compact={isCompact || undefined}
      aria-label={t('chat.plan.title')}
    >
      <button
        type="button"
        className={styles.line}
        aria-expanded={isOpen}
        aria-controls={list}
        onClick={() => setIsOpen((open) => !open)}
      >
        <Caret isOpen={isOpen} />
        <span className={styles.count}>
          {t('teamLive.plan.summary', { done, total: plan.length })}
        </span>
        {step && (
          <span className={styles.step}>
            <span aria-hidden="true">{' · '}</span>
            {step}
          </span>
        )}
      </button>
      <div className={styles.items} hidden={!isOpen}>
        <PlanItems id={list} plan={plan} isRunning={isRunning} />
      </div>
    </section>
  );
}
