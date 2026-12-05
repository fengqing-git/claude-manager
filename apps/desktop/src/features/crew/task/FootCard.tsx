import { type ReactNode, useId } from 'react';
import { classNames } from '@/ui/classNames';
import styles from './FootCard.module.css';

export type CardTone = 'quiet' | 'you' | 'danger' | 'ok' | 'live';

/** A card over a task's box, named by its heading; the tone says whose move it is. */
export function FootCard({
  tone = 'quiet',
  icon,
  title,
  aside,
  className,
  children,
}: {
  tone?: CardTone;
  icon: ReactNode;
  title: ReactNode;
  /** At the heading's end, such as how long ago. */
  aside?: ReactNode;
  className?: string | undefined;
  children?: ReactNode;
}) {
  const headId = useId();
  return (
    <section
      className={classNames(styles.card, className)}
      data-tone={tone}
      aria-labelledby={headId}
    >
      <header className={styles.head}>
        <span className={styles.icon} aria-hidden="true">
          {icon}
        </span>
        <h3 id={headId} className={styles.title}>
          {title}
        </h3>
        {aside && <span className={styles.aside}>{aside}</span>}
      </header>
      {children}
    </section>
  );
}
