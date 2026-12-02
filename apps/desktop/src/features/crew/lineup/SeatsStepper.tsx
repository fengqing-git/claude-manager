import { Minus, Plus } from 'lucide-react';
import { Button, Group, Input, NumberField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import { MAX_SEATS } from './model/limits';
import styles from './SeatsStepper.module.css';

/** − n ＋, the arrow keys stepping too: how many at once. */
export function SeatsStepper({
  label,
  value,
  max = MAX_SEATS,
  onChange,
  className,
}: {
  label: string;
  value: number;
  max?: number;
  onChange: (value: number) => void;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <NumberField
      aria-label={label}
      value={value}
      minValue={1}
      maxValue={max}
      step={1}
      isWheelDisabled
      formatOptions={{ maximumFractionDigits: 0, useGrouping: false }}
      onChange={(next) => {
        if (Number.isFinite(next) && next !== value) onChange(next);
      }}
      className={classNames(styles.field, className)}
    >
      <Group className={styles.group}>
        <Button slot="decrement" className={styles.step} aria-label={t('crewLineup.seats.less')}>
          <Minus aria-hidden="true" />
        </Button>
        <Input className={styles.value} />
        <Button slot="increment" className={styles.step} aria-label={t('crewLineup.seats.more')}>
          <Plus aria-hidden="true" />
        </Button>
      </Group>
    </NumberField>
  );
}
