import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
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

/**
 * A plugin page's one strong button: 「安裝」 or 「更新」 in the accent. Installed, it rests as
 * the list's grey 「已安裝」; installing, it is the same ring that stops it. An installed plugin
 * with a page of its own has 「開啟」 before it, as on its line in 「已安裝」.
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
  const open = onOpen && (
    <Button size={size} onPress={onOpen}>
      {t('plugins.action.open')}
    </Button>
  );
  if (progress !== undefined || state === 'installed' || state === 'blocked') {
    return (
      <>
        {open}
        <GetButton
          state={state}
          name={name}
          progress={progress}
          onStop={onStop}
          size={size}
          className={classNames(progress === undefined && styles.quiet, className)}
        />
      </>
    );
  }
  return (
    <>
      {open}
      <Button
        variant="primary"
        size={size}
        className={classNames(styles.action, className)}
        data-size={size}
        isDisabled={!isOffered(state)}
        aria-describedby={describedBy}
        onPress={state === 'update' ? onUpdate : onGet}
      >
        {state === 'update' ? t('store.page.update') : t('store.page.install')}
      </Button>
    </>
  );
}
