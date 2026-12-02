import { Check } from 'lucide-react';
import type { ReactNode } from 'react';
import {
  Menu as AriaMenu,
  MenuItem as AriaMenuItem,
  type MenuItemProps as AriaMenuItemProps,
  type MenuProps as AriaMenuProps,
  MenuSection as AriaMenuSection,
  type MenuSectionProps as AriaMenuSectionProps,
  Header,
  type PopoverProps,
  Separator,
} from 'react-aria-components';
import { classNames } from './classNames';
import { KeyHint } from './KeyHint';
import styles from './Menu.module.css';
import { PopoverSurface } from './Popover';

export interface MenuProps<T> extends Omit<AriaMenuProps<T>, 'className'> {
  placement?: PopoverProps['placement'];
  className?: string;
}

/** A menu in a popover; put it inside a MenuTrigger next to its button. */
export function Menu<T extends object>({
  placement = 'bottom end',
  className,
  ...props
}: MenuProps<T>) {
  return (
    <PopoverSurface placement={placement} className={styles.popover}>
      <AriaMenu {...props} className={classNames(styles.menu, className)} />
    </PopoverSurface>
  );
}

export interface MenuItemProps<T> extends Omit<AriaMenuItemProps<T>, 'className' | 'children'> {
  icon?: ReactNode;
  /** Display form of the shortcut, such as `⌥⌘R`. */
  shortcut?: string;
  /** Secondary line under the label, such as a folder path. */
  detail?: ReactNode;
  /** A short quiet figure at the end of the row, such as a count. */
  trailing?: ReactNode;
  isDestructive?: boolean;
  children: ReactNode;
}

export function MenuItem<T extends object>({
  icon,
  shortcut,
  detail,
  trailing,
  isDestructive,
  children,
  textValue,
  ...props
}: MenuItemProps<T>) {
  return (
    <AriaMenuItem
      {...props}
      textValue={textValue ?? (typeof children === 'string' ? children : undefined)}
      className={styles.item}
      data-destructive={isDestructive || undefined}
    >
      {({ selectionMode, isSelected }) => (
        <>
          {selectionMode !== 'none' && (
            <span className={styles.check}>{isSelected && <Check aria-hidden="true" />}</span>
          )}
          {icon && <span className={styles.icon}>{icon}</span>}
          <span className={styles.text}>
            <span className={styles.label}>{children}</span>
            {detail && <span className={styles.detail}>{detail}</span>}
          </span>
          {trailing && <span className={styles.trailing}>{trailing}</span>}
          {shortcut && <KeyHint keys={shortcut} className={styles.shortcut} />}
        </>
      )}
    </AriaMenuItem>
  );
}

export interface MenuSectionProps<T>
  extends Omit<AriaMenuSectionProps<T>, 'className' | 'children'> {
  title?: string;
  children: ReactNode;
}

/**
 * A group of items, optionally titled. With a `selectionMode` its items are choices that show
 * a checkmark, and the title lines up with their labels.
 */
export function MenuSection<T extends object>({ title, children, ...props }: MenuSectionProps<T>) {
  const isChoice = props.selectionMode !== undefined && props.selectionMode !== 'none';
  return (
    <AriaMenuSection {...props} className={styles.section}>
      {title && (
        <Header className={styles.header} data-inset={isChoice || undefined}>
          {title}
        </Header>
      )}
      {children}
    </AriaMenuSection>
  );
}

export function MenuSeparator() {
  return <Separator className={styles.separator} />;
}
