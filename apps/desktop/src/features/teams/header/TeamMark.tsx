import { classNames } from '@/ui/classNames';
import styles from './TeamMark.module.css';
import { teamMonogram } from './teamName';

/** A team's mark: its monogram on a deep tile. Decorative: its name is beside it. */
export function TeamMark({
  name,
  size = 'regular',
  className,
}: {
  name: string;
  size?: 'small' | 'medium' | 'regular';
  className?: string;
}) {
  const letters = teamMonogram(name);
  return (
    <span
      className={classNames(styles.mark, className)}
      data-size={size}
      data-length={Array.from(letters).length}
      aria-hidden="true"
    >
      {letters}
    </span>
  );
}
