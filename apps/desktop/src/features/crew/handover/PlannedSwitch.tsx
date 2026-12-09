import { ArrowRightLeft, Clock, MessageSquarePlus, NotebookPen } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewHandoverPlan } from '@/ipc/types';
import { useWhen } from '../useWhen';
import styles from './Handover.module.css';
import { plannedWhy } from './handoverModel';

/**
 * A switch planned before the lead must stop: another lead card or a new conversation takes
 * over, once the lead wrote its note or at the latest by `until`, never in the middle of a turn
 * or a merge.
 */
export function PlannedSwitch({ plan }: { plan: CrewHandoverPlan }) {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const titleId = useId();
  const Icon = plan.to ? ArrowRightLeft : MessageSquarePlus;
  const note = plan.isAsked ? 'asked' : 'toAsk';
  return (
    <section className={styles.plan} aria-labelledby={titleId}>
      <span className={styles.planIcon} aria-hidden="true">
        <Icon strokeWidth={2} />
      </span>
      <div className={styles.planText}>
        <h3 id={titleId} className={styles.planTitle}>
          {plan.to
            ? t('crewPanels.handover.planned.to', { to: plan.to })
            : t('crewPanels.handover.planned.anew')}
        </h3>
        <p className={styles.planWhy}>
          {t(`crewPanels.handover.planned.why.${plannedWhy(plan.cause)}`)}
        </p>
        <ul className={styles.steps}>
          <li className={styles.step} data-done={plan.isAsked || undefined}>
            <NotebookPen aria-hidden="true" />
            {t(`crewPanels.handover.planned.${note}`)}
          </li>
          <li className={styles.step}>
            <Clock aria-hidden="true" />
            {t('crewPanels.handover.planned.until', { time: clock(plan.until) })}
          </li>
        </ul>
        <p className={styles.planWait}>{t('crewPanels.handover.planned.wait')}</p>
      </div>
    </section>
  );
}
