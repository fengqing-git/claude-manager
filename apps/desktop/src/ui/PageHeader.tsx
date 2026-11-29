import type { ReactNode } from 'react';
import { classNames } from './classNames';
import styles from './PageHeader.module.css';

export interface PageHeaderProps {
  title: ReactNode;
  /** A quiet fact beside the title, such as 「3 個執行中」. Never a sentence. */
  meta?: ReactNode;
  /** Buttons at the trailing end, such as 「新增帳號」. */
  actions?: ReactNode;
  className?: string;
}

/**
 * The top of a page, on the same line as the window buttons. Its h1 receives focus after
 * navigation, so screen readers announce where the person landed; the empty area also
 * drags the window.
 */
export function PageHeader({ title, meta, actions, className }: PageHeaderProps) {
  return (
    <header className={classNames(styles.header, className)} data-tauri-drag-region>
      <div className={styles.titles} data-tauri-drag-region>
        <h1 className={styles.title} tabIndex={-1} data-page-title>
          {title}
        </h1>
        {meta && <span className={styles.meta}>{meta}</span>}
      </div>
      {actions && <div className={styles.actions}>{actions}</div>}
    </header>
  );
}
