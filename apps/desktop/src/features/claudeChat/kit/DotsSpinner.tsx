import styles from './DotsSpinner.module.css';
import { stillWhenUnseen } from './stillWhenUnseen';

/** Four dots that fold toward the middle and back: the mark of a turn at work. */
export function DotsSpinner({ isSmall, label }: { isSmall?: boolean; label?: string }) {
  const dots = (
    <>
      <span />
      <span />
      <span />
      <span />
    </>
  );
  return label ? (
    <span
      ref={stillWhenUnseen}
      className={styles.spinner}
      data-small={isSmall || undefined}
      role="img"
      aria-label={label}
    >
      {dots}
    </span>
  ) : (
    <span
      ref={stillWhenUnseen}
      className={styles.spinner}
      data-small={isSmall || undefined}
      aria-hidden="true"
    >
      {dots}
    </span>
  );
}
