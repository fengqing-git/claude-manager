import { Fragment, type ReactNode, useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { readCardDraft, useCardDraft } from './cardDraft/cardDraftStore';
import { answerQuestion, answerRequest } from './chatActions';
import type { ChatItem } from './chatModel';
import { ChatButton } from './kit/ChatButton';
import { isComposing } from './kit/isComposing';
import styles from './PermissionCard.module.css';
import { usePrimaryShortcut } from './usePrimaryShortcut';
import { useCanSkip } from './viewer/useEngineLimits';

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

interface Question {
  question: string;
  header?: string;
  multiSelect?: boolean;
  options: { label: string; description?: string }[];
}

export interface Picked {
  labels: readonly string[];
  isOther: boolean;
  other: string;
}

const NOTHING: Picked = { labels: [], isOther: false, other: '' };

export function questionsOf(input: unknown): Question[] {
  const raw = (input as { questions?: unknown } | null)?.questions;
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((entry): Question[] => {
    if (typeof entry?.question !== 'string' || !Array.isArray(entry?.options)) return [];
    return [
      {
        question: entry.question,
        header: typeof entry.header === 'string' ? entry.header : undefined,
        multiSelect: entry.multiSelect === true,
        options: entry.options.flatMap((option: { label?: unknown; description?: unknown }) =>
          typeof option?.label === 'string'
            ? [
                {
                  label: option.label,
                  description:
                    typeof option.description === 'string' ? option.description : undefined,
                },
              ]
            : [],
        ),
      },
    ];
  });
}

/** One question's answer in the form the CLI takes; empty until something is picked. */
export function answerOf(question: Question, picked: Picked): string {
  const other = picked.isOther ? picked.other.trim() : '';
  if (question.multiSelect) return [...picked.labels, ...(other ? [other] : [])].join(', ');
  return picked.isOther ? other : (picked.labels[0] ?? '');
}

export function QuestionCard({
  tabId,
  item,
  isFirst,
  badge,
  keys,
}: {
  tabId: string;
  item: RequestItem;
  /** The first waiting card takes ⌘↩. */
  isFirst: boolean;
  /** Its place among the waiting cards, beside the first question. */
  badge?: ReactNode;
  /** The keys on the submit button. */
  keys?: ReactNode;
}) {
  const { t } = useTranslation();
  const canSkip = useCanSkip(tabId);
  const skipNote = useId();
  const questions = questionsOf(item.input);
  const [picks = [], setPicks] = useCardDraft(tabId, item.id, 'picks');
  const submitButton = useRef<HTMLButtonElement>(null);
  const otherOptions = useRef<(HTMLInputElement | null)[]>([]);

  const update = (index: number, change: (picked: Picked) => Picked) => {
    const current = readCardDraft(tabId, item.id).picks ?? [];
    setPicks(
      questions.map((_, at) => {
        const picked = current[at] ?? NOTHING;
        return at === index ? change(picked) : picked;
      }),
    );
  };
  const answers = questions.map((question, index) => answerOf(question, picks[index] ?? NOTHING));
  const isComplete = answers.every((answer) => answer.length > 0);
  const submit = () => {
    if (!isComplete) return;
    answerQuestion(
      tabId,
      item.id,
      Object.fromEntries(
        questions.map((question, index) => [question.question, answers[index] ?? '']),
      ),
    );
  };
  usePrimaryShortcut(submitButton, isFirst, isComplete ? submit : null);

  return (
    <section className={styles.card} aria-label={t('chat.question.label')}>
      {questions.map((question, index) => {
        const picked = picks[index] ?? NOTHING;
        const type = question.multiSelect ? 'checkbox' : 'radio';
        const group = `${item.id}-${index}`;
        return (
          <Fragment key={question.question}>
            {index > 0 && <div className={styles.separator} aria-hidden="true" />}
            <fieldset className={styles.block}>
              <legend className={styles.legend}>
                {question.header && <span className={styles.badge}>{question.header}</span>}
                <span className={styles.legendText}>{question.question}</span>
                {index === 0 && badge}
              </legend>
              <div className={styles.options}>
                {question.options.map((option) => {
                  const isChecked = picked.labels.includes(option.label);
                  return (
                    <label
                      key={option.label}
                      className={styles.option}
                      data-checked={isChecked || undefined}
                    >
                      <input
                        type={type}
                        name={group}
                        checked={isChecked}
                        onChange={() =>
                          update(index, (current) =>
                            question.multiSelect
                              ? {
                                  ...current,
                                  labels: isChecked
                                    ? current.labels.filter((label) => label !== option.label)
                                    : [...current.labels, option.label],
                                }
                              : { ...current, labels: [option.label], isOther: false },
                          )
                        }
                      />
                      <span className={styles.optionText}>
                        <span className={styles.optionLabel}>{option.label}</span>
                        {option.description && (
                          <span className={styles.optionDetail}>{option.description}</span>
                        )}
                      </span>
                    </label>
                  );
                })}
                <label className={styles.option} data-checked={picked.isOther || undefined}>
                  <input
                    ref={(element) => {
                      otherOptions.current[index] = element;
                    }}
                    type={type}
                    name={group}
                    checked={picked.isOther}
                    onChange={() =>
                      update(index, (current) =>
                        question.multiSelect
                          ? { ...current, isOther: !current.isOther }
                          : { ...current, isOther: true, labels: [] },
                      )
                    }
                  />
                  <span className={styles.optionText}>
                    <span className={styles.optionLabel}>{t('chat.question.other')}</span>
                  </span>
                </label>
                {picked.isOther && (
                  <input
                    className={styles.input}
                    data-other
                    aria-label={t('chat.question.otherLabel', { question: question.question })}
                    placeholder={t('chat.question.otherPlaceholder')}
                    value={picked.other}
                    onChange={(event) =>
                      update(index, (current) => ({ ...current, other: event.target.value }))
                    }
                    onKeyDown={(event) => {
                      if (isComposing(event)) return;
                      if (event.key === 'Enter' && !event.shiftKey) {
                        event.preventDefault();
                        submit();
                      } else if (event.key === 'Escape') {
                        // Leaves the field only: unhandled, Esc would stop the turn.
                        event.preventDefault();
                        otherOptions.current[index]?.focus({ preventScroll: true });
                      }
                    }}
                  />
                )}
              </div>
            </fieldset>
          </Fragment>
        );
      })}
      <div className={styles.actions} data-sticky>
        <div className={styles.refuse}>
          <ChatButton
            isDisabled={!canSkip}
            aria-describedby={canSkip ? undefined : skipNote}
            onPress={() => answerRequest(tabId, item.id, 'deny')}
          >
            {t('chat.question.skip')}
          </ChatButton>
          {!canSkip && (
            <span id={skipNote} className={styles.refuseNote}>
              {t('chat.engine.skipUnavailable')}
            </span>
          )}
        </div>
        <div className={styles.accept}>
          <ChatButton
            ref={submitButton}
            variant="primary"
            isDisabled={!isComplete}
            onPress={submit}
          >
            {t('chat.question.submit')}
            {keys}
          </ChatButton>
        </div>
      </div>
    </section>
  );
}
