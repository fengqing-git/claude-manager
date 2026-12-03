import { Outlet } from '@tanstack/react-router';
import { useDeliveryToasts } from '@/features/accounts/delivery/useDeliveryToasts';
import { MailboxRenewalReminder } from '@/features/accounts/mailboxRenewal/MailboxRenewalReminder';
import { AuthGate } from '@/features/auth/AuthGate';
import { useAuthGate } from '@/features/auth/useAuthGate';
import { RequiredUpdateScreen } from '@/features/updates/RequiredUpdateScreen';
import { UpdateWaiter } from '@/features/updates/UpdateWaiter';
import { useUpdateStatus } from '@/ipc/queries';
import { QuitDialog } from './QuitDialog';
import { useChromeFailures } from './useChromeFailures';
import { useLoginLinkToasts } from './useLoginLinkToasts';
import { useMenuActions } from './useMenuActions';

/**
 * The app behind the gate, with what only the main window has: menu items, sign-in links, word
 * of an account's Chrome that could not open,
 * word of accounts the company delivers, which may arrive during the first-run flow too, and
 * the reminder to renew a team-managed seat's mailbox.
 */
function MainWindowContent() {
  useMenuActions();
  useLoginLinkToasts();
  useChromeFailures();
  useDeliveryToasts();
  return (
    <>
      <Outlet />
      <MailboxRenewalReminder />
    </>
  );
}

/**
 * The main window: a required update comes first, then signing in, before every page, the
 * first-run flow included. Quitting works either way, and so does waiting for turns to end
 * before updating.
 */
export function MainWindowLayout() {
  const gate = useAuthGate();
  const { data: update } = useUpdateStatus();
  return (
    <>
      {update?.required ? (
        <RequiredUpdateScreen status={update} />
      ) : gate.screen === 'open' ? (
        <MainWindowContent />
      ) : (
        <AuthGate gate={gate} />
      )}
      <QuitDialog />
      <UpdateWaiter />
    </>
  );
}
