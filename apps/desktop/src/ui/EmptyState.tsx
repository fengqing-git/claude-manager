import type { ReactNode } from 'react';
import { classNames } from './classNames';
import styles from './EmptyState.module.css';

export interface EmptyStateProps {
  icon?: ReactNode;
  title: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
  /** A quieter line under the actions, such as "開啟分頁時會自動啟動。" */
  footnote?: ReactNode;
  headingLevel?: 2 | 3;
  className?: string;
}

/** What a view shows before it has content, with the action that fills it. */
export function EmptyState({
  icon,
  title,
  description,
  actions,
  footnote,
  headingLevel = 2,
  className,
}: EmptyStateProps) {
  const Heading = headingLevel === 2 ? 'h2' : 'h3';
  return (
    <div className={classNames(styles.empty, className)}>
      {icon && (
        <div className={styles.icon} aria-hidden="true">
          {icon}
        </div>
      )}
      <Heading className={styles.title}>{title}</Heading>
      {description && <p className={styles.description}>{description}</p>}
      {actions && <div className={styles.actions}>{actions}</div>}
      {footnote && <p className={styles.footnote}>{footnote}</p>}
    </div>
  );
}
