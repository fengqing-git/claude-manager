import { useTranslation } from 'react-i18next';
import type { PairedPhone } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { showToast } from '@/ui/Toast';
import { unverifiedHint } from './presence';
import { usePresenceGate } from './usePresenceGate';
import type { useRemoteActions } from './useRemoteActions';

const TURNED_ON = {
  canSend: 'settings.phone.switchOn.canSend',
  canAnswer: 'settings.phone.switchOn.canAnswer',
  canStartStop: 'settings.phone.switchOn.canStartStop',
} as const;

/**
 * 「送出訊息」, 「回答核准與提問」 or 「啟動與停止帳號」 on one phone. On waits for the system's verification, with no
 * question of its own first; a computer with nothing to verify with turns it on with the app's
 * confirmation alone, and a notification says so. Off is at once, through `turnOff`.
 */
export function usePhoneSwitch(
  phone: PairedPhone,
  key: keyof typeof TURNED_ON,
  actions: ReturnType<typeof useRemoteActions>,
  turnOff: (key: keyof typeof TURNED_ON) => void,
) {
  const { t } = useTranslation();
  const gate = usePresenceGate(phone[key]);

  const change = async (isOn: boolean) => {
    if (!isOn) {
      gate.clear();
      turnOff(key);
      return;
    }
    const answer = await gate.run(() => actions.turnOn(phone, key));
    if (answer?.isUnverified) {
      showToast({
        tone: 'warn',
        title: t(TURNED_ON[key], { name: phone.name }),
        description: t(unverifiedHint(isWindows())),
      });
    }
  };

  return { presence: gate.state, change: (isOn: boolean) => void change(isOn) };
}
