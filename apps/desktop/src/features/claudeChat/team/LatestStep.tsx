import { useTranslation } from 'react-i18next';
import { DotsSpinner } from '../kit/DotsSpinner';
import { stepLine } from './stepLine';
import styles from './TeamTaskCard.module.css';

/** 正在編輯 `src/app.ts`: the step in words, what it acts on as code that gives way first. */
export function LatestStep({ step }: { step: string }) {
  const { t } = useTranslation();
  const line = stepLine(step, t);
  return (
    <p className={styles.step} title={step}>
      <DotsSpinner isSmall />
      <span className="visually-hidden">{t('team.card.step')}</span>
      <span className={styles.stepLabel}>{line.label}</span>
      {line.detail && (
        <span className={styles.stepDetail} data-code={line.isCode || undefined}>
          {line.detail}
        </span>
      )}
      {line.after && <span className={styles.stepLabel}>{line.after}</span>}
    </p>
  );
}
