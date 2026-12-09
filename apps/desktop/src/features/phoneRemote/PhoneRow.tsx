import {
  ChevronRight,
  Ellipsis,
  Eye,
  PenLine,
  ShieldAlert,
  SquareTerminal,
  Trash,
} from 'lucide-react';
import { useId } from 'react';
import { Button as AriaButton, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { PairedPhone } from '@/ipc/types';
import type { ListMotionRowProps } from '@/lib/motion/useListMotion';
import { useFormat } from '@/lib/useFormat';
import { Chip } from '@/ui/Chip';
import { ContextMenu, useContextMenu } from '@/ui/ContextMenu';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem, MenuSeparator } from '@/ui/Menu';
import { SettingsRow } from '@/ui/SettingsGroup';
import { PhoneGlyph } from './PhoneGlyph';
import styles from './PhoneRow.module.css';
import { phoneState, platformName } from './phoneText';
import { phoneLevel } from './switchRules';

export interface PhoneRowProps {
  phone: PairedPhone;
  now: number;
  /** From the list's `useListMotion`. */
  motion?: ListMotionRowProps;
  onOpen: (phone: PairedPhone) => void;
  onRename: (phone: PairedPhone) => void;
  onRemove: (phone: PairedPhone) => void;
}

const LEVEL_KEYS = {
  viewOnly: 'settings.phone.viewOnly',
  send: 'settings.phone.level.send',
  sendAndAnswer: 'settings.phone.level.sendAndAnswer',
  fullAccess: 'settings.phone.level.fullAccess',
  terminal: 'settings.phone.level.terminal',
} as const;

const LEVEL_ICONS = {
  viewOnly: <Eye aria-hidden="true" />,
  fullAccess: <ShieldAlert aria-hidden="true" />,
  terminal: <SquareTerminal aria-hidden="true" />,
} as const;

/**
 * How much the phone may do, in a word: looking only, full access and the terminal carry an
 * icon, the last two in the warning color wherever the phone is listed; starting and stopping
 * accounts follows when it is on.
 */
function PhoneLevelText({ phone }: { phone: PairedPhone }) {
  const { t } = useTranslation();
  const level = phoneLevel(phone);
  const icon = level in LEVEL_ICONS ? LEVEL_ICONS[level as keyof typeof LEVEL_ICONS] : null;
  const words = t(LEVEL_KEYS[level]);
  return (
    <span className={styles.level} data-level={level}>
      {icon}
      {phone.canStartStop ? t('settings.phone.level.withStartStop', { level: words }) : words}
    </span>
  );
}

/**
 * One paired phone: its name, 「使用中」 while it has a session open, the platform, how much it
 * may do, and when it was last seen. The whole row opens its sheet; ⋯ (also on right-click)
 * renames or removes it.
 */
export function PhoneRow({ phone, now, motion, onOpen, onRename, onRemove }: PhoneRowProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const { triggerProps, state: contextMenu } = useContextMenu();
  const detailId = useId();
  const state = phoneState(phone, (at) => format.relative(at, now), t);
  const menuLabel = t('settings.phone.more', { name: phone.name });

  const items = (
    <>
      <MenuItem id="rename" icon={<PenLine />} onAction={() => onRename(phone)}>
        {t('settings.phone.renameMenu')}
      </MenuItem>
      <MenuSeparator />
      <MenuItem id="remove" icon={<Trash />} isDestructive onAction={() => onRemove(phone)}>
        {t('settings.phone.removeMenu')}
      </MenuItem>
    </>
  );

  return (
    <SettingsRow
      {...triggerProps}
      as="li"
      className={styles.row}
      {...motion}
      data-signed-out={phone.isSignedOut || undefined}
    >
      <div className={styles.layout}>
        <PhoneGlyph platform={phone.platform} isOnline={phone.isOnline} />
        <div className={styles.text}>
          <span className={styles.heading}>
            <AriaButton
              className={styles.target}
              aria-describedby={detailId}
              onPress={() => onOpen(phone)}
            >
              <span className={styles.name} title={phone.name}>
                {phone.name}
              </span>
            </AriaButton>
            {phone.isConnected && (
              <Chip variant="ok" className={styles.chip}>
                {t('settings.phone.inUse')}
              </Chip>
            )}
          </span>
          <span id={detailId} className={styles.detail}>
            {platformName(phone.platform, t)}
            <span aria-hidden="true"> · </span>
            <PhoneLevelText phone={phone} />
            <span aria-hidden="true"> · </span>
            <span data-problem={state.isProblem || undefined}>{state.text}</span>
          </span>
        </div>
        <MenuTrigger>
          <IconButton size="small" label={menuLabel} icon={<Ellipsis />} />
          <Menu aria-label={menuLabel}>{items}</Menu>
        </MenuTrigger>
        <ChevronRight className={styles.chevron} aria-hidden="true" />
      </div>
      <ContextMenu state={contextMenu} aria-label={menuLabel}>
        {items}
      </ContextMenu>
    </SettingsRow>
  );
}
