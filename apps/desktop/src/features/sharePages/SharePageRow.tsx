import {
  ArrowUpRight,
  CalendarClock,
  Copy,
  Ellipsis,
  ExternalLink,
  ShieldAlert,
  Trash,
} from 'lucide-react';
import { useId } from 'react';
import { Link, MenuTrigger, SubmenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import type { SharePage } from '@/ipc/types';
import type { ListMotionRowProps } from '@/lib/motion/useListMotion';
import { useFormat } from '@/lib/useFormat';
import { Chip, type ChipProps } from '@/ui/Chip';
import { ContextMenu, useContextMenu } from '@/ui/ContextMenu';
import { CopyButton } from '@/ui/CopyButton';
import { IconButton } from '@/ui/IconButton';
import { announce } from '@/ui/LiveRegion';
import { Menu, MenuItem, MenuSeparator } from '@/ui/Menu';
import { SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import { showToast } from '@/ui/Toast';
import {
  displayLink,
  EXPIRY_CHOICES,
  type ExpiryChoice,
  formatDay,
  openableLink,
  type PageState,
  pageState,
} from './pageText';
import styles from './SharePageRow.module.css';
import { usePageMeta } from './usePageMeta';
import { useSharePageActions } from './useSharePageActions';

const CHIPS: Record<Exclude<PageState, null>, ChipProps['variant']> = {
  disabled: 'neutral',
  expired: 'warn',
  locked: 'danger',
};

export interface SharePageRowProps {
  page: SharePage;
  now: number;
  onDelete: (page: SharePage) => void;
  /** From the list's `useListMotion`. */
  motion?: ListMotionRowProps;
}

/**
 * One published page: its title and what a visitor meets, its link with where it came from,
 * copying, the ⋯ menu (also on right-click) and the switch that turns the link off or on.
 */
export function SharePageRow({ page, now, onDelete, motion }: SharePageRowProps) {
  const { t } = useTranslation();
  const host = useHost();
  const format = useFormat();
  const meta = usePageMeta();
  const actions = useSharePageActions();
  const detailsId = useId();
  const noteId = useId();
  const { triggerProps, state: contextMenu } = useContextMenu();
  const state = pageState(page, now);
  const link = openableLink(page.url);
  const shown = displayLink(page.url);
  const details = meta.details(page, now).join(' · ');
  const menuLabel = t('sharePages.page.more', { title: page.title });

  const open = () => {
    if (link) void host.openExternal(link);
  };
  const copy = async () => {
    await host.copyText(page.url);
    announce(t('common.copied'));
  };
  const copyFromMenu = () =>
    void host
      .copyText(page.url)
      .then(() =>
        showToast({ tone: 'success', title: t('sharePages.copied', { title: page.title }) }),
      );
  const chooseExpiry = (choice: ExpiryChoice) => actions.setExpiry(page, choice);

  const items = (
    <>
      <MenuItem id="open" icon={<ExternalLink />} isDisabled={!link} onAction={open}>
        {t('sharePages.menu.open')}
      </MenuItem>
      <MenuItem id="copy" icon={<Copy />} onAction={copyFromMenu}>
        {t('sharePages.menu.copy')}
      </MenuItem>
      <MenuSeparator />
      <SubmenuTrigger>
        <MenuItem
          id="expiry"
          icon={<CalendarClock />}
          textValue={t('sharePages.menu.expiry')}
          detail={meta.expiry(page, now)}
        >
          {t('sharePages.menu.expiry')}
        </MenuItem>
        <Menu
          placement="end top"
          aria-label={t('sharePages.menu.expiry')}
          selectionMode="single"
          disallowEmptySelection
          selectedKeys={page.expiresAt === null ? ['never'] : []}
          onSelectionChange={(keys) => {
            if (keys === 'all') return;
            const [choice] = keys;
            if (choice !== undefined) chooseExpiry(String(choice) as ExpiryChoice);
          }}
        >
          {EXPIRY_CHOICES.map((choice) => (
            <MenuItem
              key={choice.id}
              id={choice.id}
              textValue={t(`sharePages.expiry.${choice.id}`)}
              detail={
                choice.hours === null
                  ? undefined
                  : formatDay(now + choice.hours * 3_600_000, now, format.locale)
              }
            >
              {t(`sharePages.expiry.${choice.id}`)}
            </MenuItem>
          ))}
        </Menu>
      </SubmenuTrigger>
      <MenuSeparator />
      <MenuItem id="delete" icon={<Trash />} isDestructive onAction={() => onDelete(page)}>
        {t('sharePages.menu.delete')}
      </MenuItem>
    </>
  );

  return (
    <SettingsRow
      {...triggerProps}
      {...motion}
      as="li"
      className={styles.row}
      data-state={state ?? 'active'}
      label={
        <span className={styles.heading}>
          <span className={styles.title} title={page.title}>
            {page.title}
          </span>
          {state && (
            <Chip variant={CHIPS[state]} className={styles.chip}>
              {t(`sharePages.status.${state}`)}
            </Chip>
          )}
        </span>
      }
      description={
        <>
          <span className={styles.meta}>
            {link ? (
              <Link className={styles.link} onPress={open}>
                <span className={styles.address}>{shown}</span>
                <ArrowUpRight aria-hidden="true" />
                <span className="visually-hidden">{t('sharePages.menu.open')}</span>
              </Link>
            ) : (
              <span className={styles.address}>{shown}</span>
            )}
            <span className={styles.dot} aria-hidden="true">
              ·
            </span>
            <span id={detailsId} className={styles.details} title={details}>
              {details}
            </span>
          </span>
          {page.locked && (
            <span id={noteId} className={styles.note}>
              <ShieldAlert aria-hidden="true" />
              {t('sharePages.page.lockedNote')}
            </span>
          )}
        </>
      }
    >
      <CopyButton
        size="small"
        confirmsInTooltip
        label={t('sharePages.page.copy', { title: page.title })}
        onCopy={copy}
      />
      <MenuTrigger>
        <IconButton size="small" label={menuLabel} icon={<Ellipsis />} />
        <Menu aria-label={menuLabel}>{items}</Menu>
      </MenuTrigger>
      <Switch
        className={styles.switch}
        aria-label={t('sharePages.page.switch', { title: page.title })}
        aria-describedby={page.locked ? `${detailsId} ${noteId}` : detailsId}
        isSelected={page.enabled}
        isDisabled={page.locked}
        onChange={(enabled) => actions.setEnabled(page, enabled)}
      />
      <ContextMenu state={contextMenu} aria-label={menuLabel}>
        {items}
      </ContextMenu>
    </SettingsRow>
  );
}
