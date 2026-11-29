import { Radio, RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CostTier } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import pickers from '../lineup/ChoicePickers.module.css';
import styles from './CostPicker.module.css';
import { CostDots } from './Marks';

const TIERS: readonly CostTier[] = ['low', 'medium', 'high'];

/**
 * Cost as three segments, lowest first, the way effort is picked. While a worker keeps its
 * default, the default is marked faintly and none is chosen.
 */
export function CostPicker({
  label,
  value,
  followed,
  onChange,
  isDisabled,
  className,
}: {
  label: string;
  /** The person's own; null follows `followed`. */
  value: CostTier | null;
  followed: CostTier;
  onChange: (value: CostTier) => void;
  isDisabled?: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <RadioGroup
      aria-label={label}
      orientation="horizontal"
      value={value}
      isDisabled={isDisabled}
      onChange={(next) => onChange(next as CostTier)}
      className={classNames(pickers.effort, styles.cost, className)}
    >
      {TIERS.map((tier) => (
        <Radio
          key={tier}
          value={tier}
          aria-label={t(`teamsDispatch.costLong.${tier}`)}
          className={classNames(pickers.segment, styles.segment)}
          data-followed={value === null && tier === followed ? '' : undefined}
        >
          {t(`teamsDispatch.cost.${tier}`)}
          <CostDots cost={tier} />
        </Radio>
      ))}
    </RadioGroup>
  );
}
