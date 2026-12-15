import { type ReactNode, type Ref, useId } from 'react';
import { classNames } from '@/ui/classNames';
import styles from './Block.module.css';

export interface BlockProps {
  title: ReactNode;
  /** At the end of the title row. */
  trailing?: ReactNode;
  id?: string;
  /** For moving focus to the block, as the developer's name does. */
  headingRef?: Ref<HTMLHeadingElement>;
  children: ReactNode;
  className?: string;
}

/** One part of a plugin's page under its own heading. */
export function Block({ title, trailing, id, headingRef, children, className }: BlockProps) {
  const headingId = useId();
  return (
    <section id={id} className={classNames(styles.block, className)} aria-labelledby={headingId}>
      <div className={styles.head}>
        <h2
          id={headingId}
          ref={headingRef}
          tabIndex={headingRef ? -1 : undefined}
          className={styles.title}
        >
          {title}
        </h2>
        {trailing}
      </div>
      {children}
    </section>
  );
}

export function Pane({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={classNames(styles.pane, className)}>{children}</div>;
}
