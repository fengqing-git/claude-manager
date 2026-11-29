import { useEffect, useMemo } from 'react';
import { type BothSidesOpening, type DialogsContextValue, useDialogs } from '@/app/dialogs';
import { getUiPreferences } from '@/app/uiPreferences';
import type { HostBridge } from '@/ipc/client';
import { useHost } from '@/ipc/DaemonProvider';
import { desktopAppFor } from '@/ipc/desktopApp';
import type { InstanceId, InstanceView } from '@/ipc/types';
import { desktopStatusesOf } from '../desktop/desktopStatuses';
import { hasChosenBoth, rememberBothChosen } from './startMemory';
import { desktopInUse, hasLiveTabs } from './startSides';

/**
 * Gates what a person opens on one side of an account while the other is in use: a gentle
 * reminder first, unless the account was told not to, or the person already chose to keep both
 * while this 桌面版 runs. Everything is read at the moment of the press.
 */
export function bothSidesGate(
  dialogs: DialogsContextValue,
  host: HostBridge,
  instance: InstanceId,
  slot: number,
) {
  const bridge = desktopAppFor(host);
  const store = desktopStatusesOf(bridge);
  const ask = (opening: BothSidesOpening, proceed: () => void) => {
    if (getUiPreferences().bothSidesReminderOff[instance] !== true) {
      dialogs.open({ kind: 'bothSides', instanceId: instance, opening, proceed });
      return;
    }
    if (opening !== 'desktop') rememberBothChosen(store, instance);
    proceed();
  };
  const isDesktopOpen = () => bridge.isSupported && desktopInUse(store.get(instance));

  return {
    /** A new conversation or shell; asked only when it would be the first beside 桌面版. */
    beforeTab(open: () => void) {
      if (isDesktopOpen() && !hasLiveTabs(slot) && !hasChosenBoth(instance)) ask('tab', open);
      else open();
    },
    /** 桌面版, while conversations or shells of the account run here. */
    beforeDesktop(open: () => void) {
      if (!isDesktopOpen() && hasLiveTabs(slot)) ask('desktop', open);
      else open();
    },
    /** 「改用終端機版」 from the workspace while 桌面版 is in use. */
    switchToTerminal() {
      ask('switch', () => {});
    },
  };
}

/** The gate for an account on screen; it keeps 桌面版's statuses heard without re-rendering. */
export function useBothSides(view: InstanceView) {
  const dialogs = useDialogs();
  const host = useHost();
  const { id, slot } = view.instance;
  const store = desktopStatusesOf(desktopAppFor(host));
  useEffect(() => store.subscribe(() => {}), [store]);
  return useMemo(() => bothSidesGate(dialogs, host, id, slot), [dialogs, host, id, slot]);
}
