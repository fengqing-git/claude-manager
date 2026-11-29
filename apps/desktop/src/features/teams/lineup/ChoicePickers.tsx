import { Check, ChevronDown, Minus, Plus } from 'lucide-react';
import { useState } from 'react';
import { Button, Group, Input, NumberField, Radio, RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { effortLabel } from '@/features/team/effortLabel';
import { classNames } from '@/ui/classNames';
import styles from './ChoicePickers.module.css';
import type { ModelOption } from './lineupModel';

const FOLLOW = '__follow__';

/**
 * A model as a grid of choices: following someone else's first (the role's, or the agent's
 * own), then the models, the older ones behind 「更早的模型」 unless one of them is chosen.
 */
export function ModelPicker({
  label,
  follow,
  main,
  more = [],
  value,
  onChange,
  className,
}: {
  label: string;
  follow: { label: string; detail: string | null };
  main: readonly ModelOption[];
  more?: readonly ModelOption[];
  /** Null follows. */
  value: string | null;
  onChange: (value: string | null) => void;
  className?: string;
}) {
  const { t } = useTranslation();
  const isOther = value !== null && !main.some((model) => model.value === value);
  const [isOpen, setOpen] = useState(() => more.some((model) => model.value === value));
  const shownMore = isOpen ? more : [];
  const unknown =
    isOther && !more.some((model) => model.value === value) && value !== null
      ? [{ value, label: value, efforts: [] }]
      : [];
  return (
    <RadioGroup
      aria-label={label}
      value={value ?? FOLLOW}
      onChange={(next) => onChange(next === FOLLOW ? null : next)}
      className={classNames(styles.choices, className)}
    >
      <Radio value={FOLLOW} className={styles.choice}>
        {({ isSelected }) => (
          <>
            <span className={styles.choiceName}>{follow.label}</span>
            {follow.detail && <small className={styles.detail}>{follow.detail}</small>}
            {isSelected && <Check className={styles.check} aria-hidden="true" />}
          </>
        )}
      </Radio>
      {[...main, ...unknown, ...shownMore].map((model) => (
        <Radio key={model.value} value={model.value} className={styles.choice}>
          {({ isSelected }) => (
            <>
              <span className={styles.choiceName}>{model.label}</span>
              {isSelected && <Check className={styles.check} aria-hidden="true" />}
            </>
          )}
        </Radio>
      ))}
      {more.length > 0 && !isOpen && (
        <button
          type="button"
          className={styles.choice}
          data-more=""
          aria-expanded={false}
          onClick={() => setOpen(true)}
        >
          <span className={styles.choiceName}>{t('teamsSettings.popover.more')}</span>
          <ChevronDown className={styles.chevron} aria-hidden="true" />
        </button>
      )}
    </RadioGroup>
  );
}

/**
 * Reasoning effort as a segmented row, lowest first. Following, none is chosen and the one
 * followed is marked faintly.
 */
export function EffortPicker({
  label,
  efforts,
  value,
  followed,
  onChange,
  className,
}: {
  label: string;
  efforts: readonly string[];
  value: string | null;
  followed: string | null;
  onChange: (value: string) => void;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <RadioGroup
      aria-label={label}
      orientation="horizontal"
      value={value}
      onChange={onChange}
      className={classNames(styles.effort, className)}
      style={{ gridTemplateColumns: `repeat(${Math.max(1, efforts.length)}, minmax(0, 1fr))` }}
    >
      {efforts.map((effort) => (
        <Radio
          key={effort}
          value={effort}
          className={styles.segment}
          data-followed={value === null && effort === followed ? '' : undefined}
        >
          {effortLabel(effort, t)}
        </Radio>
      ))}
    </RadioGroup>
  );
}

/** − n +: how many at once, the arrow keys stepping too. */
export function Stepper({
  label,
  decreaseLabel,
  increaseLabel,
  value,
  minValue,
  maxValue,
  onChange,
}: {
  label: string;
  decreaseLabel: string;
  increaseLabel: string;
  value: number;
  minValue: number;
  maxValue: number;
  onChange: (value: number) => void;
}) {
  return (
    <NumberField
      aria-label={label}
      value={value}
      minValue={minValue}
      maxValue={maxValue}
      step={1}
      isWheelDisabled
      formatOptions={{ maximumFractionDigits: 0, useGrouping: false }}
      onChange={(next) => {
        if (Number.isFinite(next) && next !== value) onChange(next);
      }}
      className={styles.stepperField}
    >
      <Group className={styles.stepper}>
        <Button slot="decrement" className={styles.step} aria-label={decreaseLabel}>
          <Minus aria-hidden="true" />
        </Button>
        <Input className={styles.value} />
        <Button slot="increment" className={styles.step} aria-label={increaseLabel}>
          <Plus aria-hidden="true" />
        </Button>
      </Group>
    </NumberField>
  );
}
