import { type HTMLAttributes, type ReactNode, type Ref, useId } from 'react';
import { classNames } from './classNames';
import styles from './SettingsGroup.module.css';

export interface SettingsGroupProps {
  title?: ReactNode;
  description?: ReactNode;
  footer?: ReactNode;
  children: ReactNode;
  /** The rows are items of one kind, such as published pages: a list of `SettingsRow as="li"`. */
  asList?: boolean;
  className?: string;
  ref?: Ref<HTMLElement>;
}

/** A titled, opaque card of setting rows, like System Settings. */
export function SettingsGroup({
  title,
  description,
  footer,
  children,
  asList = false,
  className,
  ref,
}: SettingsGroupProps) {
  const titleId = useId();
  return (
    <section
      ref={ref}
      className={classNames(styles.group, className)}
      aria-labelledby={title ? titleId : undefined}
    >
      {(title || description) && (
        <header className={styles.header}>
          {title && (
            <h2 id={titleId} className={styles.title}>
              {title}
            </h2>
          )}
          {description && <p className={styles.description}>{description}</p>}
        </header>
      )}
      {asList ? (
        <ul className={styles.rows} aria-labelledby={title ? titleId : undefined}>
          {children}
        </ul>
      ) : (
        <div className={styles.rows}>{children}</div>
      )}
      {footer && <p className={styles.footer}>{footer}</p>}
    </section>
  );
}

export interface SettingsRowProps
  extends Omit<HTMLAttributes<HTMLElement>, 'children' | 'className'> {
  /** `li` inside a group drawn `asList`. */
  as?: 'div' | 'li';
  /** Omit for a row whose control carries its own label, such as a checkbox. */
  label?: ReactNode;
  description?: ReactNode;
  /** Id for the label so a control can use `aria-labelledby`. */
  labelId?: string;
  /** Id for the description so a control can use `aria-describedby`. */
  descriptionId?: string;
  /** The control: a switch, select, button. */
  children?: ReactNode;
  /** Stacks the control under the label, for wide controls like lists. */
  layout?: 'inline' | 'stacked';
  className?: string;
}

export function SettingsRow({
  label,
  description,
  labelId,
  descriptionId,
  children,
  layout = 'inline',
  className,
  as: Element = 'div',
  ...props
}: SettingsRowProps) {
  if (label === undefined || label === null) {
    return (
      <Element {...props} className={classNames(styles.row, className)} data-layout="full">
        {children}
      </Element>
    );
  }
  return (
    <Element {...props} className={classNames(styles.row, className)} data-layout={layout}>
      <div className={styles.text}>
        <div id={labelId} className={styles.label}>
          {label}
        </div>
        {description && (
          <div id={descriptionId} className={styles.rowDescription}>
            {description}
          </div>
        )}
      </div>
      {children && <div className={styles.control}>{children}</div>}
    </Element>
  );
}
