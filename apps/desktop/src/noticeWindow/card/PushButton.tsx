import type { ReactNode } from 'react';
import { Spinner } from '@/ui/Spinner';
import styles from './PushButton.module.css';

/**
 * The app's push button (ui/Button) as a plain element: this page is loaded for a glance, and a
 * press has to reach the card's guard before anything else.
 */
export function PushButton({
  isPrimary = false,
  isBusy = false,
  isDisabled = false,
  icon,
  children,
  onPress,
}: {
  isPrimary?: boolean;
  /** Its own work is under way. */
  isBusy?: boolean;
  isDisabled?: boolean;
  icon?: ReactNode;
  children: ReactNode;
  onPress: () => void;
}) {
  return (
    <button
      type="button"
      className={styles.button}
      data-primary={isPrimary || undefined}
      data-busy={isBusy || undefined}
      disabled={isDisabled || isBusy}
      aria-busy={isBusy || undefined}
      onClick={onPress}
    >
      {isBusy && <Spinner size="small" className={styles.spinner} />}
      {icon}
      <span className={styles.label}>{children}</span>
    </button>
  );
}
