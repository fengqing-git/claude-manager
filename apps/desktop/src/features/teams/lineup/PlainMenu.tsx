import { Check } from 'lucide-react';
import type { ReactNode } from 'react';
import {
  Header,
  Menu,
  MenuItem,
  type MenuItemProps,
  type MenuProps,
  MenuSection,
  Popover,
  type PopoverProps,
  Separator,
} from 'react-aria-components';
import { classNames } from '@/ui/classNames';
import styles from './PlainMenu.module.css';

/**
 * The 協作 page's menus (v3): an opaque panel — WKWebView draws no blur behind it — whose
 * highlighted item takes the accent, and whose choices carry a check.
 */
export function PlainMenu<T extends object>({
  placement = 'bottom start',
  className,
  triggerRef,
  isOpen,
  onOpenChange,
  ...props
}: Omit<MenuProps<T>, 'className'> & {
  placement?: PopoverProps['placement'];
  className?: string;
} & Pick<PopoverProps, 'triggerRef' | 'isOpen' | 'onOpenChange'>) {
  return (
    <Popover
      placement={placement}
      offset={6}
      containerPadding={12}
      className={styles.popover}
      triggerRef={triggerRef}
      isOpen={isOpen}
      onOpenChange={onOpenChange}
    >
      <Menu {...props} className={classNames(styles.menu, className)} />
    </Popover>
  );
}

export function PlainItem<T extends object>({
  icon,
  isDestructive,
  detail,
  children,
  textValue,
  ...props
}: Omit<MenuItemProps<T>, 'className' | 'children'> & {
  icon?: ReactNode;
  isDestructive?: boolean;
  /** Quiet words after the label, such as why it cannot be picked. */
  detail?: ReactNode;
  children: ReactNode;
}) {
  return (
    <MenuItem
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
          <span className={styles.label}>{children}</span>
          {detail && <span className={styles.detail}>{detail}</span>}
        </>
      )}
    </MenuItem>
  );
}

export function PlainSection({ title, children }: { title?: string; children: ReactNode }) {
  return (
    <MenuSection className={styles.section}>
      {title && <Header className={styles.header}>{title}</Header>}
      {children}
    </MenuSection>
  );
}

export function PlainSeparator() {
  return <Separator className={styles.separator} />;
}
