import {
  createContext,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  useContext,
} from 'react';
import { Link, SharedElement, SharedElementTransition } from 'react-aria-components';
import { classNames } from './classNames';
import styles from './SidebarItem.module.css';

export interface SidebarItemProps {
  /** Where the row leads; without it the row acts through `onPress`, such as opening a window. */
  href?: string;
  onPress?: () => void;
  label: ReactNode;
  icon?: ReactNode;
  /** Shown at the end of the row: a status dot, a count, a warning. */
  trailing?: ReactNode;
  isCurrent?: boolean;
  /** `large` is a taller row with a bigger picture, for two lines of text. */
  size?: 'regular' | 'large';
  /** Full accessible name when the row shows more than its label, such as status. */
  'aria-label'?: string;
  onContextMenu?: (event: MouseEvent<HTMLElement>) => void;
  onKeyDown?: (event: KeyboardEvent<HTMLElement>) => void;
  className?: string;
}

const GlideContext = createContext(false);

/**
 * Around a sidebar's rows: the selection is one highlight that glides from the row left to the
 * row chosen. The container must isolate (`isolation: isolate`): the highlight lies under every
 * row's content, even while it passes them.
 */
export function SidebarSelection({ children }: { children: ReactNode }) {
  return (
    <SharedElementTransition>
      <GlideContext.Provider value={true}>{children}</GlideContext.Provider>
    </SharedElementTransition>
  );
}

/** A navigation row in the sidebar. */
export function SidebarItem({
  href,
  label,
  icon,
  trailing,
  isCurrent,
  size = 'regular',
  className,
  ...props
}: SidebarItemProps) {
  const glides = useContext(GlideContext);
  return (
    <Link
      {...props}
      href={href}
      aria-current={isCurrent ? 'page' : undefined}
      data-size={size === 'large' ? 'large' : undefined}
      data-glide={glides || undefined}
      className={classNames(styles.item, className)}
    >
      {glides && (
        <SharedElement
          name="sidebar-selection"
          isVisible={isCurrent === true}
          className={styles.highlight}
          aria-hidden="true"
        />
      )}
      {icon && <span className={styles.icon}>{icon}</span>}
      <span className={styles.label}>{label}</span>
      {trailing && <span className={styles.trailing}>{trailing}</span>}
    </Link>
  );
}
