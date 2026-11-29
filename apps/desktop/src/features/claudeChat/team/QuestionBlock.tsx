import { ArrowUp, Check, MessageCircleQuestionMark } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { accountOf } from '@/features/team/collaborator';
import { type SentAnswer, useSentAnswer } from '@/features/team/question/answered';
import { questionOf } from '@/features/team/question/question';
import {
  fitsAnswer,
  MAX_ANSWER_BYTES,
  useAnswerQuestion,
} from '@/features/team/question/useAnswerQuestion';
import { toApiError } from '@/ipc/errors';
import type { TeamJob, TeamQuestion } from '@/ipc/types';
import { ChatButton } from '../kit/ChatButton';
import { ICON_SM } from '../kit/icons';
import { isComposing } from '../kit/isComposing';
import { Caret } from '../tasks/TaskCard';
import styles from './QuestionBlock.module.css';
import composer from './ReplyComposer.module.css';

/** The person's answer, written under the question; Return sends, Esc puts it away. */
function AnswerComposer({
  job,
  question,
  helperName,
  initial,
  onDone,
}: {
  job: TeamJob;
  question: TeamQuestion;
  helperName: string;
  initial: string;
  onDone: (isSent: boolean) => void;
}) {
  const { t } = useTranslation();
  const field = useRef<HTMLTextAreaElement>(null);
  const [text, setText] = useState(initial);
  const answer = useAnswerQuestion({ onSuccess: () => onDone(true) });
  const words = text.trim();
  const isTooLong = !fitsAnswer(words);
  const send = () => {
    if (words && !isTooLong && !answer.isPending && !answer.isSuccess) {
      answer.mutate({ job: job.id, question: question.id, answer: words });
    }
  };
  useEffect(() => {
    const element = field.current;
    if (!element) return;
    element.focus({ preventScroll: true });
    element.setSelectionRange(element.value.length, element.value.length);
  }, []);
  return (
    <div className={composer.composer}>
      <textarea
        ref={field}
        className={composer.field}
        rows={2}
        maxLength={MAX_ANSWER_BYTES}
        value={text}
        aria-label={t('teamChat.card.answerLabel')}
        placeholder={t('teamChat.card.answerPlaceholder', { helper: helperName })}
        readOnly={answer.isPending}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (isComposing(event)) return;
          if (event.key === 'Escape') {
            event.preventDefault();
            if (!answer.isPending) onDone(false);
          } else if (event.key === 'Enter' && !event.shiftKey) {
            event.preventDefault();
            send();
          }
        }}
      />
      <div className={composer.footer}>
        <span className={composer.hint} role="status">
          {answer.isPending
            ? t('teamChat.card.waitingRun')
            : isTooLong
              ? t('teamChat.card.tooLong')
              : ''}
        </span>
        <ChatButton variant="ghost" isDisabled={answer.isPending} onPress={() => onDone(false)}>
          {t('common.cancel')}
        </ChatButton>
        <ChatButton
          variant="primary"
          isDisabled={!words || isTooLong}
          isPending={answer.isPending}
          onPress={send}
        >
          <ArrowUp {...ICON_SM} />
          {answer.isPending ? t('teamChat.card.sending') : t('teamChat.card.send')}
        </ChatButton>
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

/** The answer that went, said quietly where the question was. */
function Answered({ helperName, sent }: { helperName: string; sent: SentAnswer }) {
  const { t } = useTranslation();
  return (
    <section className={styles.answered} aria-label={t('teamChat.card.answered')}>
      <p className={styles.answeredHead}>
        <Check {...ICON_SM} aria-hidden="true" />
        <span>{t('teamChat.card.answeredTo', { helper: helperName })}</span>
      </p>
      <p className={styles.answeredText}>{sent.text}</p>
    </section>
  );
}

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
        <Caret isOpen={isOpen} />
        {t('teamChat.card.evidence')}
      </button>
      {isOpen && (
        <p id={panel} className={styles.evidenceText}>
          {text}
        </p>
      )}
    </div>
  );
}

/**
 * The question a task stopped on, in the conversation: who asks whom and what, the answers the
 * worker offered, and 「回答」 when the person is the one asked. A question for the main
 * account only says that it waits on it.
 */
export function QuestionBlock({
  job,
  helperName,
  task,
}: {
  job: TeamJob;
  helperName: string;
  /** Which task asks, where the question stands apart from its task's row. */
  task?: string;
}) {
  const { t } = useTranslation();
  const headId = useId();
  const answerButton = useRef<HTMLButtonElement>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const sent = useSentAnswer(job.id);
  const question = questionOf(job);
  // Once answered it stays said here, until the worker asks something else.
  if (sent && (!question || question.id === sent.question)) {
    return <Answered helperName={helperName} sent={sent} />;
  }
  if (!question) return null;
  const isMine = question.to === 'owner';
  const open = (initial: string) => setDraft(initial);
  const close = (isSent: boolean) => {
    setDraft(null);
    if (!isSent) answerButton.current?.focus();
  };
  return (
    <section className={styles.question} aria-labelledby={headId} data-to={question.to}>
      <p id={headId} className={styles.head}>
        <MessageCircleQuestionMark {...ICON_SM} aria-hidden="true" />
        <span>
          {isMine
            ? task
              ? t('teamChat.card.asksTask', { helper: helperName, task })
              : t('teamChat.card.asksYou', { helper: helperName })
            : t('teamChat.card.asksMain', { helper: helperName })}
        </span>
      </p>
      <p className={styles.text}>{question.question}</p>
      {question.evidence && <Evidence text={question.evidence} />}
      {isMine && question.options && draft === null && (
        <fieldset className={styles.options}>
          <legend className="visually-hidden">{t('teamChat.card.pickOption')}</legend>
          {question.options.map((option) => (
            <button
              key={option}
              type="button"
              className={styles.option}
              onClick={() => open(option)}
            >
              {option}
            </button>
          ))}
        </fieldset>
      )}
      {isMine &&
        (draft === null ? (
          <div className={styles.actions}>
            <ChatButton ref={answerButton} variant="primary" onPress={() => open('')}>
              {t('teamChat.card.answer')}
            </ChatButton>
          </div>
        ) : (
          <AnswerComposer
            job={job}
            question={question}
            helperName={helperName}
            initial={draft}
            onDone={close}
          />
        ))}
    </section>
  );
}
