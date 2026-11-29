import { useTranslation } from 'react-i18next';
import { LocationBanner } from '@/features/updates/LocationBanner';
import { UpdateBanner } from '@/features/updates/UpdateBanner';
import { UpdateOutcomeBanner } from '@/features/updates/UpdateOutcomeBanner';
import { useConnection } from '@/ipc/DaemonProvider';
import { useAuthStatus } from '@/ipc/queries';
import type { Announcement } from '@/ipc/types';
import { useNow } from '@/lib/useFormat';
import { Banner } from '@/ui/Banner';
import { Button } from '@/ui/Button';
import styles from './Banners.module.css';
import { useDialogs } from './dialogs';
import { dismissAnnouncement, useUiPreferences } from './uiPreferences';

/** Whether an announcement is meant for now; the server filters too, but time moves on. */
function isCurrent(announcement: Announcement, now: number): boolean {
  const starts = announcement.startsAt ? Date.parse(announcement.startsAt) : Number.NaN;
  const ends = announcement.endsAt ? Date.parse(announcement.endsAt) : Number.NaN;
  return !(starts > now) && !(ends <= now);
}

/** What the people running the service want everyone to know, until each is closed. */
function Announcements() {
  const { data: status } = useAuthStatus();
  const { dismissedAnnouncements } = useUiPreferences();
  const now = useNow(60_000);
  const shown = (status?.announcements ?? []).filter(
    (announcement) =>
      isCurrent(announcement, now) && !dismissedAnnouncements.includes(announcement.id),
  );
  return shown.map((announcement) => (
    <Banner
      key={announcement.id}
      tone={announcement.level === 'warning' ? 'warn' : 'info'}
      className={styles.banner}
      onDismiss={() => dismissAnnouncement(announcement.id)}
    >
      <span className={styles.title}>{announcement.title}</span>
      {announcement.body && <span className={styles.body}>{announcement.body}</span>}
    </Banner>
  ));
}

/** Messages that apply to every page: the background service, updates, announcements. */
export function Banners() {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const {
    connection,
    recoveredFromCrash,
    dismissCrashNotice,
    stoppedForUpdate,
    dismissUpdateNotice,
  } = useConnection();
  const reconnecting = connection === 'reconnecting';
  const isUp = connection === 'connected';
  return (
    <div className={styles.banners}>
      {connection === 'connecting' && (
        <Banner tone="progress" className={styles.banner}>
          {t('banner.connecting')}
        </Banner>
      )}
      {reconnecting && (
        <Banner tone="progress" className={styles.banner}>
          {t('banner.reconnecting')}
        </Banner>
      )}
      {/* macOS waits on the person, so it asks for them rather than showing progress. */}
      {connection === 'waitingForKeychain' && (
        <Banner tone="warn" className={styles.banner}>
          {t('authGate.keychain.title')}
          <span className={styles.hint}>{t('authGate.keychain.banner')}</span>
        </Banner>
      )}
      {connection === 'incompatible' && (
        <Banner tone="warn" className={styles.banner}>
          {t('banner.incompatible')}
          <span className={styles.hint}>{t('banner.incompatibleHint')}</span>
        </Banner>
      )}
      {recoveredFromCrash && isUp && (
        <Banner
          tone="warn"
          className={styles.banner}
          onDismiss={dismissCrashNotice}
          actions={
            <Button size="small" onPress={() => dialogs.open({ kind: 'logs' })}>
              {t('common.showLogs')}
            </Button>
          }
        >
          {t('banner.crashed')}
        </Banner>
      )}
      {stoppedForUpdate && isUp && (
        <Banner tone="info" className={styles.banner} onDismiss={dismissUpdateNotice}>
          {t('banner.updated')}
        </Banner>
      )}
      <UpdateOutcomeBanner className={styles.banner} />
      <UpdateBanner className={styles.banner} />
      <LocationBanner className={styles.banner} />
      <Announcements />
    </div>
  );
}
