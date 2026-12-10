import { ShieldAlert, SquareTerminal } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { PairedPhone } from '@/ipc/types';
import { SettingsGroup } from '@/ui/SettingsGroup';
import { showToast } from '@/ui/Toast';
import { FullAccessDialog } from './FullAccessDialog';
import styles from './PhoneSheet.module.css';
import { PresenceSwitchRow } from './PresenceSwitchRow';
import { type PhoneSwitch, turnsOffWith } from './switchRules';
import { alsoOffDescription, alsoOffKey, requirementKey } from './switchText';
import { TerminalDialog } from './TerminalDialog';
import { usePhoneSwitch } from './usePhoneSwitch';
import type { useRemoteActions } from './useRemoteActions';

export interface PhoneSwitchesProps {
  phone: PairedPhone;
  actions: ReturnType<typeof useRemoteActions>;
}

/**
 * Turning a switch off turns off what builds on it, as the daemon does; a notification says
 * which went along.
 */
function useTurnOff(phone: PairedPhone, actions: ReturnType<typeof useRemoteActions>) {
  const { t } = useTranslation();
  return (key: PhoneSwitch) => {
    const also = turnsOffWith(phone, key);
    actions.turnOff(phone, key);
    if (also.length === 0) return;
    showToast({
      title: t(alsoOffKey(also)),
      description: t(alsoOffDescription(key), { name: phone.name }),
    });
  };
}

/** A label in the warning color's company: the switches that let Claude act unasked. */
function DangerLabel({ icon, children }: { icon: ReactNode; children: string }) {
  return (
    <span className={styles.dangerLabel}>
      {icon}
      {children}
    </span>
  );
}

/**
 * What this phone may do besides looking, which pairing alone allows: send, answer the cards,
 * full access and the terminal, each building on the one before, and start and stop accounts,
 * which builds on sending. Full access, the terminal and starting and stopping are off unless
 * turned on here; the first two are drawn in the warning color and asked about first. Turning
 * any of them on waits for the system to verify the person; one whose ground is off says what to
 * turn on first.
 */
export function PhoneSwitches({ phone, actions }: PhoneSwitchesProps) {
  const { t } = useTranslation();
  const [asking, setAsking] = useState<'fullAccess' | 'terminal' | null>(null);
  const turnOff = useTurnOff(phone, actions);
  const send = usePhoneSwitch(phone, 'canSend', actions, turnOff);
  const answer = usePhoneSwitch(phone, 'canAnswer', actions, turnOff);
  const startStop = usePhoneSwitch(phone, 'canStartStop', actions, turnOff);
  const needs = (key: PhoneSwitch) => {
    const missing = requirementKey(phone, key);
    return missing ? t(missing) : undefined;
  };
  const askOpen = (which: 'fullAccess' | 'terminal') => (isOpen: boolean) =>
    setAsking(isOpen ? which : null);

  return (
    <SettingsGroup>
      <PresenceSwitchRow
        label={t('settings.phone.canSend')}
        description={t('settings.phone.canSendNote')}
        isSelected={phone.canSend}
        presence={send.presence}
        purpose="switch"
        onChange={send.change}
      />
      <PresenceSwitchRow
        label={t('settings.phone.canAnswer')}
        description={t('settings.phone.canAnswerNote')}
        isSelected={phone.canAnswer}
        presence={answer.presence}
        purpose="switch"
        requirement={needs('canAnswer')}
        onChange={answer.change}
      />
      {/* The dialogs say how their verification goes, so these rows never wait. */}
      <PresenceSwitchRow
        label={
          <DangerLabel icon={<ShieldAlert aria-hidden="true" />}>
            {t('settings.phone.canUseFullAccess')}
          </DangerLabel>
        }
        description={t('settings.phone.fullAccessNote')}
        isSelected={phone.canUseFullAccess}
        presence={null}
        purpose="fullAccess"
        requirement={needs('canUseFullAccess')}
        onChange={(isOn) => (isOn ? setAsking('fullAccess') : turnOff('canUseFullAccess'))}
        switchClassName={styles.dangerSwitch}
      />
      <PresenceSwitchRow
        label={
          <DangerLabel icon={<SquareTerminal aria-hidden="true" />}>
            {t('settings.phone.canUseTerminal')}
          </DangerLabel>
        }
        description={t('settings.phone.terminalNote')}
        isSelected={phone.canUseTerminal === true}
        presence={null}
        purpose="terminal"
        requirement={needs('canUseTerminal')}
        onChange={(isOn) => (isOn ? setAsking('terminal') : turnOff('canUseTerminal'))}
        switchClassName={styles.dangerSwitch}
      />
      <PresenceSwitchRow
        label={t('settings.phone.canStartStop')}
        description={t('settings.phone.canStartStopNote')}
        isSelected={phone.canStartStop}
        presence={startStop.presence}
        purpose="switch"
        requirement={needs('canStartStop')}
        onChange={startStop.change}
      />
      <FullAccessDialog
        phone={phone}
        actions={actions}
        isOpen={asking === 'fullAccess'}
        onOpenChange={askOpen('fullAccess')}
      />
      <TerminalDialog
        phone={phone}
        actions={actions}
        isOpen={asking === 'terminal'}
        onOpenChange={askOpen('terminal')}
      />
    </SettingsGroup>
  );
}
