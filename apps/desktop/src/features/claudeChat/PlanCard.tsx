import { Check, CircleDashed } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useChatStore } from './chatStore';
import { ICON_SM } from './kit/icons';
import { stillWhenUnseen } from './kit/stillWhenUnseen';
import styles from './PlanCard.module.css';
import type { PlanItem } from './protocol';

const NO_PLAN: readonly PlanItem[] = [];

function StatusMark({ status, isRunning }: { status: PlanItem['status']; isRunning: boolean }) {
  const { t } = useTranslation();
  const label = t(`chat.plan.${status}`);
  if (status === 'completed') {
    return (
      <span className={styles.done} role="img" aria-label={label}>
        <Check size={10} strokeWidth={2.5} aria-hidden="true" />
      </span>
    );
  }
  if (status === 'in_progress') {
    return (
      <span
        ref={stillWhenUnseen}
        className={styles.progress}
        data-paused={!isRunning || undefined}
        role="img"
        aria-label={label}
      />
    );
  }
  return (
    <span className={styles.pending} role="img" aria-label={label}>
      <CircleDashed {...ICON_SM} />
    </span>
  );
}

/** The task list Claude keeps while it works, under the latest message. */
export function PlanCard({ tabId }: { tabId: string }) {
  const plan = useChatStore((state) => state.chats[tabId]?.plan ?? NO_PLAN);
  const isRunning = useChatStore((state) => state.chats[tabId]?.isRunning === true);
  return <PlanList plan={plan} isRunning={isRunning} />;
}

/** Whether a task list is shown: one with steps left, or a finished one while its turn runs. */
export function isPlanShown(plan: readonly PlanItem[], isRunning: boolean): boolean {
  return plan.length > 0 && (isRunning || plan.some((item) => item.status !== 'completed'));
}

/** The steps of a task list, each with its mark. */
export function PlanItems({
  plan,
  isRunning,
  id,
}: {
  plan: readonly PlanItem[];
  isRunning: boolean;
  id?: string;
}) {
  return (
    <ul id={id} className={styles.list}>
      {plan.map((item, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: the whole list is replaced on each update.
        <li key={index} className={styles.item} data-status={item.status}>
          <StatusMark status={item.status} isRunning={isRunning} />
          <span>{item.content}</span>
        </li>
      ))}
    </ul>
  );
}

/** A task list as the chat shows it; a finished one stays only while its turn runs. */
export function PlanList({ plan, isRunning }: { plan: readonly PlanItem[]; isRunning: boolean }) {
  const { t } = useTranslation();
  if (!isPlanShown(plan, isRunning)) return null;
  return (
    <section className={styles.plan} aria-label={t('chat.plan.title')}>
      <div className={styles.head}>{t('chat.plan.title')}</div>
      <PlanItems plan={plan} isRunning={isRunning} />
    </section>
  );
}
