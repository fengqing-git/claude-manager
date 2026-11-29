import type { ReactNode } from 'react';
import { Radio, RadioGroup, SelectionIndicator } from 'react-aria-components';
import { classNames } from './classNames';
import styles from './SegmentedControl.module.css';

export interface Segment<K extends string> {
  id: K;
  label: ReactNode;
  icon?: ReactNode;
}

export interface SegmentedControlProps<K extends string> {
  segments: readonly Segment<K>[];
  value: K;
  onChange: (value: K) => void;
  'aria-label'?: string;
  'aria-labelledby'?: string;
  'aria-describedby'?: string;
  className?: string;
  isDisabled?: boolean;
}

/** A small set of mutually exclusive choices, shown side by side. */
export function SegmentedControl<K extends string>({
  segments,
  value,
  onChange,
  className,
  isDisabled,
  ...labelling
}: SegmentedControlProps<K>) {
  return (
    <RadioGroup
      {...labelling}
      value={value}
      onChange={(next) => onChange(next as K)}
      orientation="horizontal"
      isDisabled={isDisabled}
      className={classNames(styles.group, className)}
    >
      {segments.map((segment) => (
        <Radio key={segment.id} value={segment.id} className={styles.segment}>
          <SelectionIndicator className={styles.thumb} isSelected={segment.id === value} />
          {segment.icon}
          <span>{segment.label}</span>
        </Radio>
      ))}
    </RadioGroup>
  );
}
