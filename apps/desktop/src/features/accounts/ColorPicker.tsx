import { Check } from 'lucide-react';
import type { CSSProperties } from 'react';
import { Label, Radio, RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { COLORS, type Color } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './ColorPicker.module.css';

export interface ColorPickerProps {
  value: Color;
  onChange: (color: Color) => void;
  /** Hidden when a settings row already labels the picker. */
  showLabel?: boolean;
  className?: string;
}

/** The eight account colors as swatches; each is named for screen readers. */
export function ColorPicker({ value, onChange, showLabel = true, className }: ColorPickerProps) {
  const { t } = useTranslation();
  return (
    <RadioGroup
      value={value}
      onChange={(next) => onChange(next as Color)}
      orientation="horizontal"
      className={classNames(styles.group, className)}
      aria-label={showLabel ? undefined : t('accountForm.color')}
    >
      {showLabel && <Label className={styles.label}>{t('accountForm.color')}</Label>}
      <div className={styles.swatches}>
        {COLORS.map((color) => (
          <Radio
            key={color}
            value={color}
            aria-label={t(`colors.${color}`)}
            className={styles.swatch}
            style={
              {
                '--hue': `var(--hue-${color})`,
                '--hue-fill': `var(--hue-${color}-fill)`,
              } as CSSProperties
            }
          >
            <Check aria-hidden="true" className={styles.check} />
          </Radio>
        ))}
      </div>
    </RadioGroup>
  );
}
