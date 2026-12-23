import { useNavigate, useRouter } from '@tanstack/react-router';
import { useEffect, useState, useSyncExternalStore } from 'react';
import { OverviewPage } from '@/features/accounts/OverviewPage';
import { areTabsBack, onTabsBack } from '@/features/terminal/hostRestore';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstances } from '@/ipc/queries';
import { keepLastPlace, lastPlace } from './lastPlace';

/** The account's page opens without its tabs when they take longer than this to come back. */
const TABS_WAIT_MS = 1000;

/** Where to go: an account's slot, every account's page, or null while that is not known yet. */
type Way = number | 'overview' | null;

/**
 * The window's first page when the app closed at an account: it goes on to that account and the
 * tab that was on screen, and starts nothing there. With the account or the tab gone it goes to
 * every account's page. Whoever goes elsewhere first, as from a notice or a link, leaves this page
 * and stays there. The place has to settle again: one that ends the page is not gone back to twice.
 */
export function ReturnPage() {
  const navigate = useNavigate();
  const router = useRouter();
  const [place] = useState(lastPlace);
  const { data: instances } = useInstances();
  const isKnown = instances !== undefined;
  const slot = instances?.find(({ instance }) => instance.id === place?.account)?.instance.slot;
  const areBack = useSyncExternalStore(onTabsBack, areTabsBack);
  const isTabBack = useTerminalStore(
    ({ tabs }) => place?.tab != null && slot !== undefined && tabs[place.tab]?.slot === slot,
  );
  const [isLate, setLate] = useState(false);

  useEffect(() => {
    if (!isKnown) return;
    const timer = window.setTimeout(() => setLate(true), TABS_WAIT_MS);
    return () => window.clearTimeout(timer);
  }, [isKnown]);

  const wayTo = (account: number): Way => {
    if (!place?.tab || isTabBack) return account;
    if (areBack) return 'overview';
    return isLate ? account : null;
  };
  const way: Way = !isKnown ? null : slot === undefined ? 'overview' : wayTo(slot);

  useEffect(() => {
    // Somebody may be on their way elsewhere already.
    if (way === null || router.history.location.pathname !== '/') return;
    if (way === 'overview') {
      void navigate({ to: '/accounts', replace: true });
      return;
    }
    if (place) keepLastPlace(place);
    if (place?.tab && isTabBack) useTerminalStore.getState().activateTab(way, place.tab);
    void navigate({ to: '/accounts/$slot', params: { slot: way }, replace: true });
  }, [way, place, isTabBack, navigate, router]);

  // Until the background service answers the window says what it always did.
  return isKnown ? null : <OverviewPage />;
}
