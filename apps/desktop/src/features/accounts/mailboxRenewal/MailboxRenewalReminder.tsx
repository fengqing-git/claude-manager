import { useInstances } from '@/ipc/queries';
import { RenewalReminderDialog } from './RenewalReminderDialog';
import { useRenewalReminder } from './useRenewalReminder';

/**
 * Reminds that the mailboxes of running team-managed accounts are due for renewal, as the
 * company asks (`docs/monitoring.md`, 「到期提醒」): again after each interval while they run,
 * and at once whenever one starts.
 */
export function MailboxRenewalReminder() {
  const { data: views } = useInstances();
  const { isOpen, accounts, close } = useRenewalReminder(views);
  return <RenewalReminderDialog isOpen={isOpen} accounts={accounts} onClose={close} />;
}
