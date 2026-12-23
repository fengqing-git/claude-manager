import { Outlet } from '@tanstack/react-router';
import { useChromeOffers } from '@/features/accounts/browser/useChromeOffers';
import { useDeliveryToasts } from '@/features/accounts/delivery/useDeliveryToasts';
import { MailboxRenewalReminder } from '@/features/accounts/mailboxRenewal/MailboxRenewalReminder';
import { AuthGate } from '@/features/auth/AuthGate';
import { useAuthGate } from '@/features/auth/useAuthGate';
import { NoticePlaces } from '@/features/deskNotices/NoticePlaces';
import { useEngineOffers } from '@/features/engines/offers/useEngineOffers';
import { GrantBar } from '@/features/grants/GrantBar';
import { GrantDialog } from '@/features/grants/GrantDialog';
import { useGrantToasts } from '@/features/grants/useGrantToasts';
import { useKeepPluginNames } from '@/features/plugins/pluginNames';
import { RequiredUpdateScreen } from '@/features/updates/RequiredUpdateScreen';
import { UpdateWaiter } from '@/features/updates/UpdateWaiter';
import { useUpdateStatus } from '@/ipc/queries';
import { QuitDialog } from './QuitDialog';
import { useChromeFailures } from './useChromeFailures';
import { useKeepLastPlace } from './useKeepLastPlace';
import { useLoginLinkToasts } from './useLoginLinkToasts';
import { useMenuActions } from './useMenuActions';
import { useOpenElsewhere } from './useOpenElsewhere';

/**
 * The app behind the gate, with what only the main window has: menu items, sign-in links, word
 * of an account's Chrome that could not open or that Linux asked for a page of, the question
 * whether to take over an account's app that another Claude Manager shows, the question whether
 * an account's conversations may use what somebody just signed in to its Claude Desktop with,
 * word of accounts the company delivers, which may arrive during the first-run flow too, the
 * reminder to renew a team-managed seat's mailbox, the way to what the person opens from the
 * notice window, and the installed plugins' names in the app's language, which words put together
 * outside a page use.
 */
function MainWindowContent() {
  useKeepPluginNames();
  useMenuActions();
  useLoginLinkToasts();
  useChromeFailures();
  useOpenElsewhere();
  useChromeOffers();
  useEngineOffers();
  useDeliveryToasts();
  return (
    <>
      <Outlet />
      <MailboxRenewalReminder />
      <NoticePlaces />
    </>
  );
}

/**
 * The main window: a required update comes first, then signing in, before every page, the
 * first-run flow included. Quitting works either way, and so does waiting for turns to end
 * before updating. So do the question whether someone else may operate this computer and the
 * bar that says they do. Where the person was is kept behind either of them too.
 */
export function MainWindowLayout() {
  useGrantToasts();
  useKeepLastPlace();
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
      <GrantBar />
      <GrantDialog />
      <QuitDialog />
      <UpdateWaiter />
    </>
  );
}
