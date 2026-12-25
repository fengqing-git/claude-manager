import { Check, ChevronRight } from 'lucide-react';
import type { ReactNode } from 'react';
import {
  Header,
  MenuItem,
  type MenuItemProps,
  Popover,
  type PopoverProps,
  Separator,
} from 'react-aria-components';
import styles from './ChatMenu.module.css';
import { ICON_SM } from './icons';

export function ChatPopover({
  width,
  maxWidth,
  children,
  ...props
}: Omit<PopoverProps, 'className' | 'style'> & {
  width?: number;
  /** For a menu whose rows can't wrap; the glass otherwise stops at 320px. */
  maxWidth?: number;
  children: ReactNode;
}) {
  return (
    <Popover {...props} className={styles.popover} style={{ width, maxWidth }}>
      {children}
    </Popover>
  );
}

export const menuClass = styles.menu;

/** Whether a row can be chosen now, and why not. */
export interface RowState {
  isDisabled?: boolean;
  hint?: string;
}

export function ChatMenuHeader({ children }: { children: ReactNode }) {
  return <Header className={styles.header}>{children}</Header>;
}

export function ChatMenuSeparator() {
  return <Separator className={styles.separator} />;
}

export function ChatMenuItem({
  label,
  shown = label,
  description,
  current,
  shortcut,
  isDanger,
  isAccent,
  hint,
  ...props
}: Omit<MenuItemProps, 'className' | 'children'> & {
  id: string;
  label: string;
  /** How the label is drawn, where not as plain words. */
  shown?: ReactNode;
  description?: string;
  /** Right-aligned value, before a submenu's chevron. */
  current?: string;
  shortcut?: string;
  isDanger?: boolean;
  isAccent?: boolean;
  /** Shown on hover, for what doesn't belong on the row itself. */
  hint?: string;
}) {
  return (
    <MenuItem
      {...props}
      textValue={label}
      className={styles.item}
      data-danger={isDanger || undefined}
      data-accent={isAccent || undefined}
    >
      {({ isSelected, hasSubmenu }) => (
        <>
          <span className={styles.text} title={hint}>
            <span className={styles.label}>{shown}</span>
            {description && <span className={styles.description}>{description}</span>}
          </span>
          {current && <span className={styles.value}>{current}</span>}
          {isSelected ? (
            <Check {...ICON_SM} className={styles.check} />
          ) : (
            shortcut && <span className={styles.shortcut}>{shortcut}</span>
          )}
          {hasSubmenu && <ChevronRight {...ICON_SM} className={styles.chevron} />}
        </>
      )}
    </MenuItem>
  );
}
