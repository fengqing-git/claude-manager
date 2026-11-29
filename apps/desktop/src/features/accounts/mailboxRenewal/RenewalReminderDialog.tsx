import { CalendarClock } from 'lucide-react';
import { useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Chip } from '@/ui/Chip';
import { AccountAvatar } from '../avatar/AccountAvatar';
import styles from './RenewalReminderDialog.module.css';
import type { DueView } from './renewalSchedule';
import { daysLeft, renewalWords } from './renewalText';

const MINUTE = 60_000;

interface Props {
  isOpen: boolean;
  accounts: readonly DueView[];
  /** Closed, by its button or Escape; the accounts it showed. */
  onClose: (accounts: readonly DueView[]) => void;
}

/** Expired first, then the soonest; by name within the same day. */
function byUrgency(a: DueView, b: DueView): number {
  const left = (view: DueView) =>
    view.status.renewal.expired ? -1 : daysLeft(view.status.renewal);
  return left(a) - left(b) || a.instance.name.localeCompare(b.instance.name);
}

/**
 * The company asks for the mailboxes of these running accounts to be renewed: one calm
 * warning for all of them, closed with one button. Nothing here stops the accounts working.
 */
export function RenewalReminderDialog({ isOpen, accounts, onClose }: Props) {
  const { t } = useTranslation();
  const format = useFormat();
  // While it fades out, it keeps what it showed rather than going blank.
  const last = useRef(accounts);
  if (accounts.length > 0) last.current = accounts;
  const shown = [...last.current].sort(byUrgency);
  const isSingle = shown.length === 1;
  const words = shown.map((view) => renewalWords(view.status.renewal, t, format.locale));
  const interval = Math.min(...shown.map((view) => view.status.renewal.intervalMinutes));
  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={(open) => {
        if (!open) onClose(last.current);
      }}
      icon={<CalendarClock aria-hidden="true" />}
      title={isSingle ? words[0]?.title : t('mailboxRenewal.severalTitle', { count: shown.length })}
      actions={(close) => (
        <Button variant="primary" autoFocus onPress={close}>
          {t('mailboxRenewal.acknowledge')}
        </Button>
      )}
    >
      <ul className={styles.accounts} aria-label={t('mailboxRenewal.accounts')}>
        {shown.map((view, index) => {
          const { renewal } = view.status;
          return (
            <li
              key={view.instance.id}
              className={styles.account}
              data-expired={renewal.expired || undefined}
            >
              <AccountAvatar instance={view.instance} size="medium" className={styles.avatar} />
              <div className={styles.who}>
                <span className={styles.name}>{view.instance.name}</span>
                <span className={styles.email}>{renewal.email}</span>
              </div>
              <Chip variant={renewal.expired ? 'danger' : 'warn'} className={styles.when}>
                {renewal.expired
                  ? t('mailboxRenewal.expired')
                  : t('mailboxRenewal.daysLeft', { days: daysLeft(renewal) })}
              </Chip>
              {!isSingle && <p className={styles.body}>{words[index]?.body}</p>}
            </li>
          );
        })}
      </ul>
      {isSingle && <p className={styles.message}>{words[0]?.body}</p>}
      {shown.length > 0 && (
        <p className={styles.note}>
          {t('mailboxRenewal.remindAgain', { after: format.duration(interval * MINUTE) })}
        </p>
      )}
    </AlertDialog>
  );
}
