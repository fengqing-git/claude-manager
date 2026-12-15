import type { ReactNode } from 'react';
import { classNames } from '@/ui/classNames';
import styles from './Clipped.module.css';

/**
 * Holds words someone else wrote, such as a plugin's name in a title. Combining marks piled on a
 * character are cut off at this box instead of covering the lines around it.
 */
export function Clipped({ children, className }: { children: ReactNode; className?: string }) {
  return <span className={classNames(styles.clipped, className)}>{children}</span>;
}
