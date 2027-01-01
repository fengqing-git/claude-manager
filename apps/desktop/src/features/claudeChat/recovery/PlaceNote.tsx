import { Hourglass } from 'lucide-react';
import { useLayoutEffect, useRef } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { goToChat } from '@/features/deskNotices/goToChat';
import { revealWhenHeld } from '@/features/sidebar/pendingTaskReveal';
import { Menu, MenuItem } from '@/ui/Menu';
import { ChatButton } from '../kit/ChatButton';
import { ICON } from '../kit/icons';
import { TabActivityMark } from '../TabActivityMark';
import { useTabAccount } from '../tabAccount';
import { useAgentName, useTabProvider } from '../tabProvider';
import styles from './PlaceNote.module.css';
import { type PlaceHolder, usePlaceHolders } from './placeHolders';

interface PlaceNoteProps {
  tabId: string;
  /** It goes once there is a place: whoever was at its button goes on from here. */
  onFocusLost?: (() => void) | undefined;
}

/**
 * Above the box while what was said waits because as many of the account's conversations as may
 * run at once are all needed: what it waits for, what makes room, and the way to those. Nothing
 * is broken, and it goes on by itself.
 */
export function PlaceNote({ tabId, onFocusLost }: PlaceNoteProps) {
  const { t } = useTranslation();
  const name = useAgentName(tabId);
  const provider = useTabProvider(tabId);
  const view = useTabAccount(tabId);
  const holders = usePlaceHolders(tabId);
  const limit = view?.status.providers?.find((each) => each.provider === provider)?.chatLimit
    ?.limit;

  return (
    <div className={styles.note}>
      <Hourglass {...ICON} className={styles.glyph} />
      <div className={styles.body}>
        <p className={styles.words} role="status">
          <span className={styles.what}>{t('agy.chat.place.waits')}</span>{' '}
          <span className={styles.hint}>
            {t('agy.chat.place.hint', { name, limit: limit ?? 0 })}
          </span>
        </p>
        {holders.length > 0 && (
          <WhichOnes holders={holders} slot={view?.instance.slot} onFocusLost={onFocusLost} />
        )}
      </div>
    </div>
  );
}

interface WhichOnesProps extends Pick<PlaceNoteProps, 'onFocusLost'> {
  holders: readonly PlaceHolder[];
  slot: number | undefined;
}

function WhichOnes({ holders, slot, onFocusLost }: WhichOnesProps) {
  const { t } = useTranslation();
  const button = useRef<HTMLButtonElement>(null);
  const focusLost = useRef(onFocusLost);

  useLayoutEffect(() => {
    focusLost.current = onFocusLost;
  });
  useLayoutEffect(
    () => () => {
      const isIn =
        button.current === document.activeElement || button.current?.ariaExpanded === 'true';
      if (isIn) focusLost.current?.();
    },
    [],
  );

  const show = ({ chat, activity }: PlaceHolder) => {
    // The way to stop them is in the panel.
    if (activity === 'tasks' && slot !== undefined) revealWhenHeld(slot, chat.session, null);
    goToChat(chat);
  };

  return (
    <MenuTrigger>
      <ChatButton ref={button} size="small">
        {t('agy.chat.place.which')}
      </ChatButton>
      <Menu aria-label={t('agy.chat.place.which')} placement="top end">
        {holders.map((holder) => {
          const title = holder.title || t('sidebar.newConversation');
          return (
            <MenuItem
              key={holder.chat.session}
              id={holder.chat.session}
              textValue={title}
              icon={<TabActivityMark activity={holder.activity} />}
              detail={t(`tabs.activity.${holder.activity}`)}
              onAction={() => show(holder)}
            >
              {title}
            </MenuItem>
          );
        })}
      </Menu>
    </MenuTrigger>
  );
}
