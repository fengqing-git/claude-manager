import { Star } from 'lucide-react';
import { useState } from 'react';
import { Radio, RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import styles from './StarPicker.module.css';

/** One to five stars: arrows move between them, the pointer shows what a press would give. */
export function StarPicker({
  value,
  onChange,
  autoFocus,
}: {
  value: number;
  onChange: (stars: number) => void;
  autoFocus?: boolean;
}) {
  const { t } = useTranslation();
  const [hovered, setHovered] = useState<number | null>(null);
  const shown = hovered ?? value;
  return (
    <div className={styles.picker}>
      <RadioGroup
        aria-label={t('storeCommunity.rate.starsLabel')}
        orientation="horizontal"
        value={value > 0 ? String(value) : null}
        onChange={(next) => onChange(Number(next))}
        className={styles.group}
      >
        {[1, 2, 3, 4, 5].map((stars) => (
          <Radio
            key={stars}
            value={String(stars)}
            aria-label={t('storeCommunity.rate.stars', { count: stars })}
            autoFocus={autoFocus && (value > 0 ? stars === value : stars === 1)}
            onHoverStart={() => setHovered(stars)}
            onHoverEnd={() => setHovered((current) => (current === stars ? null : current))}
            className={styles.star}
            data-on={stars <= shown || undefined}
          >
            <Star aria-hidden="true" />
          </Radio>
        ))}
      </RadioGroup>
      <p className={styles.meaning} aria-hidden="true">
        {shown > 0 ? t(`storeCommunity.rate.meaning.${shown as 1 | 2 | 3 | 4 | 5}`) : ' '}
      </p>
    </div>
  );
}
