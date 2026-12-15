import type { ReactNode } from 'react';
import styles from './PluginNotice.module.css';

export interface PluginNoticeProps {
  icon: ReactNode;
  title: string;
  /** One more sentence at most. */
  description?: string;
  /** Someone else's words shown as they are, such as the reason a plugin was stopped. */
  quote?: { label: string; text: string };
  action?: ReactNode;
  /** `compact` for the small places: a settings section, the toolbar's popover. */
  density?: 'page' | 'compact';
  /** Announced when it appears, as a status. */
  isLive?: boolean;
}

/** What the app shows where a plugin's page can't (yet): never an empty frame. */
export function PluginNotice({
  icon,
  title,
  description,
  quote,
  action,
  density = 'page',
  isLive = false,
}: PluginNoticeProps) {
  return (
    <div className={styles.notice} data-density={density} role={isLive ? 'status' : undefined}>
      <div className={styles.icon} aria-hidden="true">
        {icon}
      </div>
      <div className={styles.words}>
        <p className={styles.title}>{title}</p>
        {description && <p className={styles.description}>{description}</p>}
        {quote && (
          <figure className={styles.quote}>
            <figcaption className={styles.quoteLabel}>{quote.label}</figcaption>
            <blockquote className={styles.quoteText}>{quote.text}</blockquote>
          </figure>
        )}
      </div>
      {action && <div className={styles.action}>{action}</div>}
    </div>
  );
}
