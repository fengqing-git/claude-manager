import { type ReactNode, useId } from 'react';
import { InfoTip } from '../ui/InfoTip';
import styles from './ProjectSheet.module.css';

/** One part of the project's settings: a word, what adds to it, and what it is behind the ⓘ. */
export function Section({
  title,
  about,
  action,
  children,
}: {
  title: string;
  about?: ReactNode;
  action?: ReactNode;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <section className={styles.section} aria-labelledby={id}>
      <div className={styles.sectionHead}>
        <h3 id={id} className={styles.sectionTitle}>
          {title}
        </h3>
        {about && <InfoTip label={title}>{about}</InfoTip>}
        <span className={styles.spacer} />
        {action}
      </div>
      {children}
    </section>
  );
}
