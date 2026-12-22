import { PanelLeftClose, PanelLeftOpen, PanelRightClose, PanelRightOpen } from 'lucide-react';
import type { ReactNode, Ref } from 'react';
import { Button as AriaButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import { Tooltip } from '@/ui/Tooltip';
import styles from './PanelToggle.module.css';

const ICONS = {
  start: { shown: PanelLeftClose, hidden: PanelLeftOpen },
  end: { shown: PanelRightClose, hidden: PanelRightOpen },
} as const;

/** What a hidden list has that asks for the person: an answer, or a look. */
export type PanelSignal = 'waiting' | 'unseen';

/** The dot on a hidden list's toggle: amber for an answer, the accent for a look. */
export function PanelSignalDot({ signal }: { signal: PanelSignal }) {
  return <span className={styles.signal} data-activity={signal} aria-hidden="true" />;
}

export interface PanelToggleButtonProps {
  /** Which side of the conversation the list is on. */
  side: 'start' | 'end';
  /** What pressing it does, also its tooltip. */
  label: string;
  /** What the hidden list has to say, read out after the label. */
  note?: string | undefined;
  /** The list it shows and hides. */
  controls: string | undefined;
  isShown: boolean;
  onPress: () => void;
  ref?: Ref<HTMLButtonElement>;
  className?: string | undefined;
  /** The mark on the icon's corner while the list is hidden. */
  children?: ReactNode;
}

/** Hides or shows the list beside a conversation, from the end of its bar nearest the list. */
export function PanelToggleButton({
  side,
  label,
  note,
  controls,
  isShown,
  className,
  children,
  ...button
}: PanelToggleButtonProps) {
  const { t } = useTranslation();
  const Icon = ICONS[side][isShown ? 'shown' : 'hidden'];
  return (
    <Tooltip content={label}>
      <AriaButton
        {...button}
        className={classNames(styles.toggle, className)}
        aria-label={note ? `${label}${t('common.listSeparator')}${note}` : label}
        aria-expanded={isShown}
        aria-controls={controls}
      >
        <Icon aria-hidden="true" />
        {children}
      </AriaButton>
    </Tooltip>
  );
}
