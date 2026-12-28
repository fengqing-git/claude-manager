import type { ReactNode } from 'react';
import { FindScopeContext } from '../find/findReveal';
import styles from './SeveralMessages.module.css';

/** Messages that went in as one, each drawn as it would be alone: for find they are one item. */
export function SeveralMessages({
  item,
  isPart = false,
  children,
}: {
  item: string;
  /** Inside another such row, which is named for find as a whole. */
  isPart?: boolean;
  children: ReactNode;
}) {
  return (
    <div className={styles.several} data-item-id={isPart ? undefined : item}>
      <FindScopeContext.Provider value={[item]}>{children}</FindScopeContext.Provider>
    </div>
  );
}
