import { Star } from 'lucide-react';
import type { CSSProperties } from 'react';
import { classNames } from '@/ui/classNames';
import styles from './Stars.module.css';

export interface StarsProps {
  /** 0 to 5; a part of a star fills in proportion. */
  value: number;
  size?: 'tiny' | 'small' | 'medium' | 'large';
  className?: string;
}

/** Five stars in a quiet neutral ink: ratings inform, they don't decorate. Decorative. */
export function Stars({ value, size = 'small', className }: StarsProps) {
  return (
    <span className={classNames(styles.stars, className)} data-size={size} aria-hidden="true">
      {[0, 1, 2, 3, 4].map((index) => {
        const share = Math.min(1, Math.max(0, value - index));
        if (share >= 0.95) return <Star key={index} className={styles.star} />;
        if (share <= 0.05) return <Star key={index} className={styles.empty} />;
        return (
          <span key={index} className={styles.part} style={{ '--_share': share } as CSSProperties}>
            <Star className={styles.empty} />
            <Star className={styles.star} />
          </span>
        );
      })}
    </span>
  );
}
