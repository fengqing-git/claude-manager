import { ArrowUp, ChevronDown, Square } from 'lucide-react';
import { Button, Menu, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ChatMenuItem, ChatPopover, menuClass } from '@/features/claudeChat/kit/ChatMenu';
import { ChatTooltip } from '@/features/claudeChat/kit/ChatTooltip';
import sendStyles from '@/features/claudeChat/SendControls.module.css';
import { classNames } from '@/ui/classNames';
import styles from './TaskComposer.module.css';

const SEND_ICON = { size: 16, strokeWidth: 2.4, 'aria-hidden': true } as const;

/**
 * What the box's one button does now: send what is written, or, with nothing written while the
 * task runs, pause it (neutral, as the chat's Stop).
 */
export interface SteerAction {
  kind: 'send' | 'stop';
  label: string;
  /** A sentence under the label in the tooltip. */
  description?: string;
  keys?: string;
  isDisabled: boolean;
  onPress: () => void;
}

/** Another way to send, behind the button's chevron. */
export interface SteerChoice {
  id: string;
  label: string;
  description?: string;
  keys?: string;
  onPress: () => void;
}

/**
 * At the end of the task's box: one button in the chat's Send disc. When there is more than one
 * way to send, a chevron on the same capsule offers them all; the disc keeps the default.
 */
export function SteerControls({
  action,
  choices,
}: {
  action: SteerAction;
  choices?: readonly SteerChoice[];
}) {
  const { t } = useTranslation();
  const isStop = action.kind === 'stop';
  const isSplit = choices !== undefined && !isStop;
  const main = (
    <ChatTooltip content={action.label} description={action.description} keys={action.keys}>
      <Button
        className={classNames(sendStyles.send, isSplit && styles.splitMain)}
        data-kind={isStop ? 'stop' : undefined}
        aria-label={action.label}
        isDisabled={action.isDisabled}
        onPress={action.onPress}
      >
        {isStop ? (
          <Square size={11} fill="currentColor" strokeWidth={0} aria-hidden="true" />
        ) : (
          <ArrowUp {...SEND_ICON} />
        )}
      </Button>
    </ChatTooltip>
  );
  if (!isSplit) return <span className={styles.controls}>{main}</span>;
  return (
    <span className={classNames(styles.controls, styles.split)}>
      {main}
      <MenuTrigger>
        <ChatTooltip content={t('teamSteer.moreWays')}>
          <Button
            className={classNames(sendStyles.send, styles.splitMenu)}
            aria-label={t('teamSteer.moreWays')}
            isDisabled={action.isDisabled}
          >
            <ChevronDown size={13} strokeWidth={2.4} aria-hidden="true" />
          </Button>
        </ChatTooltip>
        <ChatPopover placement="top end" offset={8} width={280}>
          <Menu
            aria-label={t('teamSteer.moreWays')}
            className={menuClass}
            onAction={(key) => choices.find((choice) => choice.id === key)?.onPress()}
          >
            {choices.map((choice) => (
              <ChatMenuItem
                key={choice.id}
                id={choice.id}
                label={choice.label}
                description={choice.description}
                shortcut={choice.keys}
              />
            ))}
          </Menu>
        </ChatPopover>
      </MenuTrigger>
    </span>
  );
}
