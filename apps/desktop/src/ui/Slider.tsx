import type { ReactNode } from 'react';
import {
  Slider as AriaSlider,
  Label,
  SliderOutput,
  SliderThumb,
  SliderTrack,
} from 'react-aria-components';
import { classNames } from './classNames';
import styles from './Slider.module.css';

export interface SliderProps {
  /** Its name for assistive technology; the row beside it shows it to the eye. */
  label: string;
  value: number;
  minValue: number;
  maxValue: number;
  step?: number;
  /** How the value reads, to the eye and to assistive technology. */
  formatOptions?: Intl.NumberFormatOptions;
  /** What shows beside the track, when it should say more than the formatted number. */
  output?: (value: number) => ReactNode;
  onChange: (value: number) => void;
  /** Once the thumb is let go or a key moved it: the place to save. */
  onChangeEnd?: (value: number) => void;
  isDisabled?: boolean;
  'aria-describedby'?: string;
  className?: string;
}

/** A track with a round thumb, as in System Settings, and the value at its end. */
export function Slider({
  label,
  value,
  minValue,
  maxValue,
  step = 1,
  formatOptions,
  output,
  onChange,
  onChangeEnd,
  isDisabled,
  className,
  'aria-describedby': describedBy,
}: SliderProps) {
  return (
    <AriaSlider
      aria-describedby={describedBy}
      className={classNames(styles.slider, className)}
      value={value}
      minValue={minValue}
      maxValue={maxValue}
      step={step}
      formatOptions={formatOptions}
      isDisabled={isDisabled}
      onChange={(next) => onChange(next as number)}
      onChangeEnd={(next) => onChangeEnd?.(next as number)}
    >
      <Label className="visually-hidden">{label}</Label>
      <SliderTrack className={styles.track}>
        {({ state }) => (
          <>
            <span className={styles.fill} style={{ width: `${state.getThumbPercent(0) * 100}%` }} />
            <SliderThumb className={styles.thumb} />
          </>
        )}
      </SliderTrack>
      <SliderOutput className={styles.output}>
        {({ state }) => (output ? output(state.getThumbValue(0)) : state.getThumbValueLabel(0))}
      </SliderOutput>
    </AriaSlider>
  );
}
