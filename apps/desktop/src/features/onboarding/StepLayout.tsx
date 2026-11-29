import type { ReactNode } from 'react';
import styles from './StepLayout.module.css';

export interface StepLayoutProps {
  icon?: ReactNode;
  title: ReactNode;
  /** One short line at most. */
  subtitle?: ReactNode;
  children?: ReactNode;
  /** The quiet way out, such as 「上一步」, at the leading end. */
  secondary?: ReactNode;
  /** The step's main button(s), at the trailing end; the primary one goes last. */
  primary?: ReactNode;
  /** The first and last pages center their header under a larger mark. */
  hero?: boolean;
}

/**
 * The card every step sits in: icon, title, at most one line, the content, and a footer
 * whose buttons stay in reach while long content scrolls.
 */
export function StepLayout({
  icon,
  title,
  subtitle,
  children,
  secondary,
  primary,
  hero,
}: StepLayoutProps) {
  return (
    <section className={styles.step} data-hero={hero || undefined}>
      <header className={styles.header}>
        {icon && (
          <div className={styles.icon} aria-hidden="true">
            {icon}
          </div>
        )}
        <div className={styles.titles}>
          <h1 className={styles.title} tabIndex={-1} data-page-title>
            {title}
          </h1>
          {subtitle && <p className={styles.subtitle}>{subtitle}</p>}
        </div>
      </header>
      {children && <div className={styles.body}>{children}</div>}
      {(secondary || primary) && (
        <footer className={styles.footer}>
          <div className={styles.secondary}>{secondary}</div>
          <div className={styles.primary}>{primary}</div>
        </footer>
      )}
    </section>
  );
}
