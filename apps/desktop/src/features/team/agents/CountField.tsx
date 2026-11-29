import { Minus, Plus } from 'lucide-react';
import type { KeyboardEvent, ReactNode } from 'react';
import { Group, Input, TextField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import { FieldHelp, FieldLabel, fieldStyles } from '@/ui/FieldParts';
import styles from './CountField.module.css';

/**
 * A whole number of at least `min`, with no upper limit. The text is the value: every keystroke
 * reaches the form at once, so saving never waits for a blur. − and + change it by exactly one
 * per click, with no press-and-hold repeat; ↑ and ↓ do the same from the keyboard.
 */
export function CountField({
  label,
  description,
  errorMessage,
  value,
  onChange,
  min = 1,
}: {
  label: ReactNode;
  description?: ReactNode;
  errorMessage?: ReactNode;
  /** Digits as typed; empty while the field is being cleared. */
  value: string;
  onChange: (value: string) => void;
  min?: number;
}) {
  const { t } = useTranslation();
  const parsed = Number.parseInt(value, 10);
  const current = Number.isFinite(parsed) ? parsed : min;
  const step = (delta: number) => onChange(String(Math.max(min, current + delta)));
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
    event.preventDefault();
    step(event.key === 'ArrowUp' ? 1 : -1);
  };
  return (
    <TextField
      value={value}
      onChange={(text) => onChange(text.replace(/\D/g, ''))}
      isInvalid={errorMessage ? true : undefined}
      className={fieldStyles.field}
    >
      <FieldLabel>{label}</FieldLabel>
      <Group className={classNames(fieldStyles.box, styles.group)} isInvalid={!!errorMessage}>
        <Input
          className={classNames(fieldStyles.input, styles.input)}
          inputMode="numeric"
          autoComplete="off"
          onKeyDown={onKeyDown}
        />
        <span className={styles.steppers}>
          <button
            type="button"
            tabIndex={-1}
            className={styles.step}
            aria-label={t('common.decrease')}
            disabled={current <= min}
            onClick={() => step(-1)}
          >
            <Minus aria-hidden="true" />
          </button>
          <button
            type="button"
            tabIndex={-1}
            className={styles.step}
            aria-label={t('common.increase')}
            onClick={() => step(1)}
          >
            <Plus aria-hidden="true" />
          </button>
        </span>
      </Group>
      <FieldHelp description={description} errorMessage={errorMessage} />
    </TextField>
  );
}
