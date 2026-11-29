import type { HTMLAttributes, ReactNode, Ref } from 'react';
import { Button as AriaButton, Link } from 'react-aria-components';
import { classNames } from './classNames';
import styles from './List.module.css';

export interface ListGroupProps {
  children: ReactNode;
  ref?: Ref<HTMLUListElement>;
  'aria-label'?: string;
  'aria-labelledby'?: string;
  className?: string;
}

/** One rounded glass container whose rows are separated by inset hairlines. */
export function ListGroup({ children, className, ...props }: ListGroupProps) {
  return (
    <ul {...props} className={classNames(styles.group, className)}>
      {children}
    </ul>
  );
}

export interface ListRowProps extends HTMLAttributes<HTMLLIElement> {
  children: ReactNode;
}

/**
 * A row of a `ListGroup`. Lay its content out with the feature's own grid; a
 * `ListRowLink` or `ListRowButton` inside makes the whole row its target, while buttons and
 * menus in the row keep working on their own.
 */
export function ListRow({ children, className, ...props }: ListRowProps) {
  return (
    <li {...props} className={classNames(styles.row, className)}>
      {children}
    </li>
  );
}

export interface ListRowTargetProps {
  children: ReactNode;
  'aria-label'?: string;
  className?: string;
}

/** Text inside a row that navigates; the whole row answers to it. */
export function ListRowLink({
  href,
  children,
  className,
  ...props
}: ListRowTargetProps & { href: string }) {
  return (
    <Link {...props} href={href} className={classNames(styles.target, className)}>
      {children}
    </Link>
  );
}

/** Text inside a row that opens something, such as an editor; the whole row answers to it. */
export function ListRowButton({
  onPress,
  children,
  className,
  ...props
}: ListRowTargetProps & { onPress: () => void }) {
  return (
    <AriaButton {...props} onPress={onPress} className={classNames(styles.target, className)}>
      {children}
    </AriaButton>
  );
}
