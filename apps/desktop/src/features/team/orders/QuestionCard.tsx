import { Check, ChevronRight, MessageCircleQuestionMark } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import type { TeamJob, TeamQuestion } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { TextArea } from '@/ui/TextArea';
import { accountOf } from '../collaborator';
import { type SentAnswer, useSentAnswer } from '../question/answered';
import { questionOf } from '../question/question';
import { fitsAnswer, useAnswerQuestion } from '../question/useAnswerQuestion';
import { clearAnswerFocus, useAnswerFocus } from './answerFocus';
import { submitOnCommandReturn } from './commandReturn';
import { isLateAnswer } from './orderModel';
import styles from './QuestionCard.module.css';
import { useAfter } from './useAfter';

/** The run may take a while to stop; say so only once the wait is noticeable. */
const SETTLING_NOTE_MS = 600;

/** What the worker based its question on, folded until wanted. */
function Evidence({ text }: { text: string }) {
  const { t } = useTranslation();
  const panel = useId();
  const [isOpen, setIsOpen] = useState(false);
  return (
    <div className={styles.evidence}>
      <button
        type="button"
        className={styles.fold}
        aria-expanded={isOpen}
        aria-controls={panel}
        onClick={() => setIsOpen((open) => !open)}
      >
        <ChevronRight className={styles.caret} data-open={isOpen || undefined} aria-hidden="true" />
        {t('teamChat.card.evidence')}
      </button>
      <p id={panel} className={styles.evidenceText} hidden={!isOpen}>
        {text}
      </p>
    </div>
  );
}

/**
 * The person's answer: the worker's suggestions fill the field, which stays theirs to change.
 * The daemon may hold the answer for up to a minute and a half while the run stops; the form
 * says so and sends once.
 */
function AnswerForm({
  job,
  question,
  helperName,
}: {
  job: TeamJob;
  question: TeamQuestion;
  helperName: string;
}) {
  const { t } = useTranslation();
  const field = useRef<HTMLDivElement>(null);
  const [text, setText] = useState('');
  const answer = useAnswerQuestion();
  const isSettling = useAfter(answer.isPending, SETTLING_NOTE_MS);
  const isFocusWanted = useAnswerFocus((state) => state.job === job.id);
  const words = text.trim();
  const isTooLong = !fitsAnswer(words);
  const options = question.options ?? [];
  const focusField = () => field.current?.querySelector('textarea')?.focus();
  useEffect(() => {
    if (!isFocusWanted) return;
    clearAnswerFocus();
    field.current?.scrollIntoView?.({ block: 'nearest' });
    field.current?.querySelector('textarea')?.focus({ preventScroll: true });
  }, [isFocusWanted]);
  const send = () => {
    if (!words || isTooLong || answer.isPending) return;
    answer.mutate({ job: job.id, question: question.id, answer: words });
  };
  const onKeyDown = submitOnCommandReturn(send, answer.isPending);
  return (
    <div className={styles.form}>
      {options.length > 0 && (
        <fieldset className={styles.options} aria-label={t('teamChat.card.pickOption')}>
          {options.map((option) => (
            <button
              key={option}
              type="button"
              className={styles.option}
              aria-pressed={words === option}
              disabled={answer.isPending}
              onClick={() => {
                setText(option);
                focusField();
              }}
            >
              {option}
            </button>
          ))}
        </fieldset>
      )}
      <div ref={field}>
        <TextArea
          label={t('teamChat.card.answerLabel')}
          placeholder={t('teamChat.card.answerPlaceholder', { helper: helperName })}
          rows={3}
          value={text}
          onChange={setText}
          onKeyDown={onKeyDown}
          isReadOnly={answer.isPending}
          errorMessage={isTooLong ? t('teamChat.card.tooLong') : undefined}
        />
      </div>
      <div className={styles.footer}>
        <span className={styles.settling} role="status">
          {isSettling ? t('teamChat.card.waitingRun') : ''}
        </span>
        <Button
          variant="primary"
          isPending={answer.isPending}
          isDisabled={!words || isTooLong}
          onPress={send}
        >
          {answer.isPending ? t('teamChat.card.sending') : t('teamChat.card.send')}
        </Button>
      </div>
      {answer.isError && (
        <ErrorNotice
          error={toApiError(answer.error)}
          title={t('teamChat.card.answerFailed')}
          tone="warn"
          instanceId={accountOf(job)}
        />
      )}
    </div>
  );
}

/** The answer that went, said quietly where the question was until the work goes on. */
function Answered({ helperName, sent }: { helperName: string; sent: SentAnswer }) {
  const { t } = useTranslation();
  return (
    // Where the focus goes once the question it was in is gone; said politely as it comes.
    <section
      className={styles.answered}
      data-slot="note"
      data-answered
      role="status"
      tabIndex={-1}
      aria-label={t('teamChat.card.answeredTo', { helper: helperName })}
    >
      <p className={styles.answeredHead}>
        <Check aria-hidden="true" />
        <span>{t('teamChat.card.answeredTo', { helper: helperName })}</span>
      </p>
      <p className={styles.answeredText}>{sent.text}</p>
    </section>
  );
}

/**
 * The question a task stopped on, at the top of its details: who asks whom and what, and the
 * answer form when the person is the one asked. A question for the main account only says it
 * waits, until it has waited long; then the person may answer it instead.
 */
export function QuestionCard({ job, helperName }: { job: TeamJob; helperName: string }) {
  const { t } = useTranslation();
  const format = useFormat();
  const headId = useId();
  const now = useNow(60_000);
  const sent = useSentAnswer(job.id);
  const isFocusWanted = useAnswerFocus((state) => state.job === job.id);
  const [isAnsweringMain, setIsAnsweringMain] = useState(false);
  const question = questionOf(job);
  const isLate = question !== null && isLateAnswer(question, now);
  useEffect(() => {
    if (isFocusWanted && isLate) setIsAnsweringMain(true);
  }, [isFocusWanted, isLate]);
  if (!question) {
    const goesOn = job.state === 'queued' || job.state === 'starting';
    return sent && goesOn ? <Answered helperName={helperName} sent={sent} /> : null;
  }
  const isMine = question.to === 'owner';
  const waited = format.duration(Math.max(0, now - Date.parse(question.askedAt)));
  return (
    <section
      className={styles.card}
      data-to={question.to}
      data-slot="note"
      aria-labelledby={headId}
    >
      <header className={styles.head}>
        <MessageCircleQuestionMark className={styles.mark} aria-hidden="true" />
        <h3 id={headId} className={styles.title}>
          {isMine
            ? t('teamChat.card.asksYou', { helper: helperName })
            : t('teamChat.card.asksMain', { helper: helperName })}
        </h3>
        <span className={styles.when}>{format.relative(question.askedAt, now)}</span>
      </header>
      <p className={styles.question}>{question.question}</p>
      {question.evidence && <Evidence text={question.evidence} />}
      {!isMine && isLate && !isAnsweringMain && (
        <div className={styles.late}>
          <p>{t('teamOrders.question.late', { time: waited, name: helperName })}</p>
          <Button onPress={() => setIsAnsweringMain(true)}>
            {t('teamOrders.question.answerYourself')}
          </Button>
        </div>
      )}
      {(isMine || isAnsweringMain) && (
        <AnswerForm job={job} question={question} helperName={helperName} />
      )}
    </section>
  );
}
