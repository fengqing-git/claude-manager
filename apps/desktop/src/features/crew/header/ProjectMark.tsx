import { classNames } from '@/ui/classNames';
import styles from './ProjectMark.module.css';
import { monogram } from './projectName';

/** A project's mark: its monogram on a deep tile. Decorative: its name is beside it. */
export function ProjectMark({
  name,
  size = 'regular',
  className,
}: {
  name: string;
  size?: 'small' | 'medium' | 'regular';
  className?: string;
}) {
  const letters = monogram(name);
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
