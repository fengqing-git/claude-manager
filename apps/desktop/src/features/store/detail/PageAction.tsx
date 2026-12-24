import type { RefObject } from 'react';
import { useTranslation } from 'react-i18next';
import { useNoteFocus } from '@/features/plugins/installed';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import { useSettledPress } from '@/ui/useSettledPress';
import { isOffered } from '../data/pluginState';
import { GetButton } from '../parts/GetButton';
import type { OfferState } from '../types';
import styles from './PageAction.module.css';

export interface PageActionProps {
  state: OfferState;
  name: string;
  progress?: number;
  onGet: () => void;
  onUpdate: () => void;
  onStop: () => void;
  /** Opens the installed plugin's own page, from 「開啟」 beside the button. */
  onOpen?: () => void;
  /** Points at the line saying why it can't be had now. */
  describedBy?: string;
  size: 'regular' | 'large';
  className?: string;
}

/** The page's title, wherever on the page the button is: in its head or in the header. */
const pageTitle: RefObject<HTMLElement | null> = {
  get current() {
    return document.querySelector<HTMLElement>('h1[data-page-title]');
  },
};

/**
 * A plugin page's one strong button: 「安裝」 or 「更新」 in the accent. Installed, it rests as
 * the list's grey 「已安裝」; installing, it is the same ring that stops it. An installed plugin
 * with a page of its own has 「開啟」 before it, as on its line in 「已安裝」. The keyboard follows
 * the button as it changes, and goes to the page's title once there is none.
 */
export function PageAction({
  state,
  name,
  progress,
  onGet,
  onUpdate,
  onStop,
  onOpen,
  describedBy,
  size,
  className,
}: PageActionProps) {
  const { t } = useTranslation();
  const isRunning = progress !== undefined;
  const isUpdate = state === 'update';
  const focus = useNoteFocus(pageTitle);
  const press = useSettledPress(isRunning && isUpdate, isUpdate ? onUpdate : onGet);
  return (
    <>
      {onOpen && (
        <Button size={size} onPress={onOpen}>
          {t('plugins.action.open')}
        </Button>
      )}
      <div className={styles.main} {...focus}>
        {isRunning || state === 'installed' || state === 'blocked' ? (
          <GetButton
            state={state}
            name={name}
            progress={progress}
            onStop={onStop}
            size={size}
            className={classNames(!isRunning && styles.quiet, className)}
          />
        ) : (
          <Button
            variant="primary"
            size={size}
            className={classNames(styles.action, className)}
            data-size={size}
            isDisabled={!isOffered(state)}
            aria-describedby={describedBy}
            {...press}
          >
            {isUpdate ? t('store.page.update') : t('store.page.install')}
          </Button>
        )}
      </div>
    </>
  );
}
