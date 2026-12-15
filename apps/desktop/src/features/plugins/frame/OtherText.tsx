import { classNames } from '@/ui/classNames';
import styles from './OtherText.module.css';

/**
 * Someone else's words (a plugin's name, a page's title, a publisher, the reason it was stopped)
 * as plain text on one line, clipped to its box: marks stacked on a letter can't reach the lines
 * around it, and direction marks stay inside.
 */
export function OtherText({ children, className }: { children: string; className?: string }) {
  return <span className={classNames(styles.otherText, className)}>{children}</span>;
}
