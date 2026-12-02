import { MessageCircleQuestionMark } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewQuestion } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { TalkButton } from '../ui/TalkButton';
import styles from './QuestionCard.module.css';

/**
 * The question a task stopped on, over the box its answer is written in: each suggested answer is
 * one press. One for 監工 only says it waits, until the person steps in.
 */
export function QuestionCard({
  question,
  isAnswering,
  isPending,
  onAnswer,
  onStepIn,
}: {
  question: CrewQuestion;
  /** The person answers it: it is theirs, or they stepped in for 監工. */
  isAnswering: boolean;
  isPending: boolean;
  onAnswer: (answer: string) => void;
  onStepIn: () => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(60_000);
  const headId = useId();
  const options = question.options ?? [];
  return (
    <section className={styles.card} data-to={question.to} aria-labelledby={headId}>
      <header className={styles.head}>
        <MessageCircleQuestionMark className={styles.mark} aria-hidden="true" />
        <h3 id={headId} className={styles.title}>
          {t(`crew.question.${question.to}`)}
        </h3>
        <span className={styles.when}>{format.relative(question.at, now)}</span>
      </header>
      <p className={styles.text}>{question.text}</p>
      {isAnswering ? (
        options.length > 0 && (
          <fieldset className={styles.options} aria-label={t('crew.question.options')}>
            {options.map((option) => (
              <button
                key={option}
                type="button"
                className={styles.option}
                disabled={isPending}
                onClick={() => onAnswer(option)}
              >
                {option}
              </button>
            ))}
          </fieldset>
        )
      ) : (
        <TalkButton variant="link" size="small" className={styles.step} onPress={onStepIn}>
          {t('crew.question.stepIn')}
        </TalkButton>
      )}
    </section>
  );
}
