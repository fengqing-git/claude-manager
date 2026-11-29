import { TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { PhoneNotice } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Banner } from '@/ui/Banner';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import styles from './PhoneNotices.module.css';
import { SignOutPhoneDialog } from './SignOutPhoneDialog';
import { useNoticeActions } from './useNoticeActions';

export interface PhoneNoticesProps {
  notices: readonly PhoneNotice[];
  now: number;
  /** `stacked` puts the buttons under the words, for the narrow pairing sheet. */
  layout?: 'banner' | 'stacked';
  className?: string;
}

/**
 * What the daemon points out about phones, above the list: a phone that signed in to the member
 * (it may not be the person's), and a lost phone the server did not sign out. Each says what
 * to do; closing one keeps the phone as it is.
 */
export function PhoneNotices({ notices, now, layout = 'banner', className }: PhoneNoticesProps) {
  const { t } = useTranslation();
  const [confirming, setConfirming] = useState<PhoneNotice | null>(null);
  const actions = useNoticeActions();
  if (notices.length === 0) return null;
  const Notice = layout === 'stacked' ? NoticeCallout : NoticeBanner;
  return (
    <section
      className={classNames(styles.notices, className)}
      aria-label={t('settings.phone.notice.label')}
    >
      {notices.map((notice) => (
        <Notice
          key={notice.device}
          notice={notice}
          now={now}
          isSigningOut={actions.signingOut === notice.device}
          onSignOut={() =>
            notice.kind === 'newPhone' ? setConfirming(notice) : actions.signOut(notice)
          }
          onDismiss={() => actions.dismiss(notice)}
        />
      ))}
      {confirming && (
        <SignOutPhoneDialog
          isOpen
          notice={confirming}
          isPending={actions.signingOut === confirming.device}
          onConfirm={() => actions.signOut(confirming, () => setConfirming(null))}
          onOpenChange={(isOpen) => {
            if (!isOpen) setConfirming(null);
          }}
        />
      )}
    </section>
  );
}

interface NoticeBannerProps {
  notice: PhoneNotice;
  now: number;
  isSigningOut: boolean;
  onSignOut: () => void;
  onDismiss: () => void;
}

/** What a notice says and what its button does. */
function useNoticeText(notice: PhoneNotice, now: number) {
  const { t } = useTranslation();
  const format = useFormat();
  const time = format.relative(notice.at, now);
  const isNew = notice.kind === 'newPhone';
  return {
    title: isNew
      ? t('settings.phone.notice.newPhone')
      : t('settings.phone.notice.signOutFailed', { name: notice.name ?? '' }),
    detail: isNew
      ? notice.name
        ? t('settings.phone.notice.detail', { name: notice.name, time })
        : t('settings.phone.notice.unnamedDetail', { time })
      : time,
    action: isNew ? t('settings.phone.notice.signOut') : t('settings.phone.notice.retry'),
    keep: isNew ? t('settings.phone.notice.mine') : t('common.dismiss'),
  };
}

function NoticeBanner({ notice, now, isSigningOut, onSignOut, onDismiss }: NoticeBannerProps) {
  const { title, detail, action } = useNoticeText(notice, now);
  return (
    <Banner
      tone="warn"
      actions={
        <Button size="small" isPending={isSigningOut} onPress={onSignOut}>
          {action}
        </Button>
      }
      onDismiss={onDismiss}
    >
      <span className={styles.text}>
        <span className={styles.title}>{title}</span>
        <span className={styles.detail}>{detail}</span>
      </span>
    </Banner>
  );
}

/** The same notice with its buttons on a line of their own. */
function NoticeCallout({ notice, now, isSigningOut, onSignOut, onDismiss }: NoticeBannerProps) {
  const { title, detail, action, keep } = useNoticeText(notice, now);
  return (
    <div className={styles.callout} role="status">
      <span className={styles.calloutIcon} aria-hidden="true">
        <TriangleAlert />
      </span>
      <span className={styles.text}>
        <span className={styles.title}>{title}</span>
        <span className={styles.detail}>{detail}</span>
      </span>
      <span className={styles.calloutActions}>
        <Button size="small" isPending={isSigningOut} onPress={onSignOut}>
          {action}
        </Button>
        <Button size="small" variant="plain" onPress={onDismiss}>
          {keep}
        </Button>
      </span>
    </div>
  );
}
