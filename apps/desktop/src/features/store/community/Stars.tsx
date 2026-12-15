import { Star } from 'lucide-react';
import { classNames } from '@/ui/classNames';
import styles from './Stars.module.css';

/**
 * Five stars in the neutral grey of ratings, filled up to `value` (a fraction fills part of a
 * star). Decorative unless given a label: the number is said beside it or in what holds it.
 */
export function Stars({
  value,
  size = 'small',
  label,
  className,
}: {
  value: number;
  size?: 'tiny' | 'small' | 'medium' | 'large';
  label?: string;
  className?: string;
}) {
  const stars = [1, 2, 3, 4, 5].map((place) => {
    const fill = Math.min(1, Math.max(0, value - place + 1));
    return (
      <span key={place} className={styles.star}>
        <Star className={styles.empty} />
        {fill > 0 && (
          <Star
            className={styles.full}
            style={fill < 1 ? { clipPath: `inset(0 ${(1 - fill) * 100}% 0 0)` } : undefined}
          />
        )}
      </span>
    );
  });
  const classes = classNames(styles.stars, className);
  return label ? (
    <span className={classes} data-size={size} role="img" aria-label={label}>
      {stars}
    </span>
  ) : (
    <span className={classes} data-size={size} aria-hidden="true">
      {stars}
    </span>
  );
}
