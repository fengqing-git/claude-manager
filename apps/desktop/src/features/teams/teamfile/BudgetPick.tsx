import { type KeyboardEvent, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { typedBudget } from '../learning/budget';
import { type PickOption, SentencePick } from './SentencePick';
import styles from './TeamFile.module.css';

const FREE = 'free';
const OTHER = 'other';

/**
 * A budget's blue words: 不限, a few common numbers, and 「其他…」, which turns the words into a
 * small box to type any number in (0 for no limit). Enter keeps it, Escape leaves it as it was.
 */
export function BudgetPick({
  label,
  value,
  choices,
  word,
  isDisabled,
  onChange,
}: {
  /** What it sets, as a screen reader hears it. */
  label: string;
  /** The limit; none is no limit. */
  value: number | undefined;
  choices: readonly number[];
  /** A number as the menu says it: 「8 小時」. */
  word: (count: number) => string;
  isDisabled?: boolean;
  /** 0 removes the limit. */
  onChange: (value: number) => void;
}) {
  const { t } = useTranslation();
  const [isTyping, setTyping] = useState(false);
  if (isTyping) {
    return (
      <BudgetInput
        label={label}
        value={value}
        onDone={(typed) => {
          setTyping(false);
          if (typed !== null && typed !== (value ?? 0)) onChange(typed);
        }}
      />
    );
  }
  const options: PickOption<number | typeof FREE | typeof OTHER>[] = [
    { id: FREE, label: t('teamsDispatch.policy.unlimited') },
    ...choices.map((id) => ({ id, label: word(id) })),
    { id: OTHER, label: t('teamsLearning.budget.other') },
  ];
  return (
    <SentencePick<number | typeof FREE | typeof OTHER>
      label={label}
      value={value ?? FREE}
      isDisabled={isDisabled}
      options={options}
      onChange={(next) => {
        if (next === OTHER) setTyping(true);
        else onChange(next === FREE ? 0 : next);
      }}
    />
  );
}

/** The typed number: kept on Enter or leaving the box, dropped on Escape or when not a number. */
function BudgetInput({
  label,
  value,
  onDone,
}: {
  label: string;
  value: number | undefined;
  onDone: (typed: number | null) => void;
}) {
  const { t } = useTranslation();
  const hintId = useId();
  const [text, setText] = useState(value === undefined ? '' : String(value));
  const [isWrong, setWrong] = useState(false);
  const keep = () => {
    if (text.trim() === '') return onDone(null);
    const typed = typedBudget(text);
    if (typed === null) {
      setWrong(true);
      return;
    }
    onDone(typed);
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'Enter') {
      event.preventDefault();
      keep();
    } else if (event.key === 'Escape') {
      // The sheet stays open: Escape only leaves the box.
      event.preventDefault();
      event.stopPropagation();
      onDone(null);
    }
  };
  return (
    <span className={styles.pickTyping}>
      <input
        // biome-ignore lint/a11y/noAutofocus: the person just asked for this box from the menu.
        autoFocus
        className={styles.pickInput}
        inputMode="numeric"
        enterKeyHint="done"
        size={5}
        maxLength={7}
        value={text}
        aria-label={t('teamsLearning.budget.otherLabel', { label })}
        aria-invalid={isWrong || undefined}
        aria-describedby={isWrong ? hintId : undefined}
        onChange={(event) => {
          setText(event.target.value);
          setWrong(false);
        }}
        onKeyDown={onKeyDown}
        onBlur={() => {
          // Leaving a box that holds no number puts the words back as they were.
          if (text.trim() === '' || typedBudget(text) === null) onDone(null);
          else keep();
        }}
      />
      {isWrong && (
        <span id={hintId} className={styles.pickWrong} role="alert">
          {t('teamsLearning.budget.notNumber')}
        </span>
      )}
    </span>
  );
}
