import { ShieldAlert } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { PairedPhone } from '@/ipc/types';
import { SettingsGroup } from '@/ui/SettingsGroup';
import { showToast } from '@/ui/Toast';
import { FullAccessDialog } from './FullAccessDialog';
import styles from './PhoneSheet.module.css';
import { PresenceSwitchRow } from './PresenceSwitchRow';
import { missingFor, type PhoneSwitch, turnsOffWith } from './switchRules';
import { usePhoneSwitch } from './usePhoneSwitch';
import type { useRemoteActions } from './useRemoteActions';

export interface PhoneSwitchesProps {
  phone: PairedPhone;
  actions: ReturnType<typeof useRemoteActions>;
}

/** What to turn on first, for a switch whose ground is off. */
function requirementKey(missing: readonly PhoneSwitch[]) {
  if (missing.length === 0) return null;
  if (missing.length > 1) return 'settings.phone.needs.sendAndAnswer';
  return missing[0] === 'canSend' ? 'settings.phone.needs.send' : 'settings.phone.needs.answer';
}

/** Which switches went off along, by what a change can take with it. */
function alsoOffKey(also: readonly PhoneSwitch[]) {
  const has = (key: PhoneSwitch) => also.includes(key);
  if (has('canStartStop')) {
    if (has('canUseFullAccess')) return 'settings.phone.alsoOff.all';
    if (has('canAnswer')) return 'settings.phone.alsoOff.answerAndStartStop';
    return 'settings.phone.alsoOff.startStop';
  }
  if (also.length > 1) return 'settings.phone.alsoOff.both';
  return also[0] === 'canAnswer'
    ? 'settings.phone.alsoOff.answer'
    : 'settings.phone.alsoOff.fullAccess';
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
      description:
        key === 'canSend'
          ? t('settings.phone.alsoOff.viewOnly', { name: phone.name })
          : t('settings.phone.alsoOff.needsAnswer'),
    });
  };
}

/**
 * What this phone may do besides looking, which pairing alone allows: send, answer the cards,
 * and full access, each building on the one before, and start and stop accounts, which builds
 * on sending. Full access and starting and stopping are off unless turned on here; full access
 * is drawn in the warning color and asked about first. Turning any of them on waits for the
 * system to verify the person; one whose ground is off says what to turn on first.
 */
export function PhoneSwitches({ phone, actions }: PhoneSwitchesProps) {
  const { t } = useTranslation();
  const [isConfirming, setConfirming] = useState(false);
  const turnOff = useTurnOff(phone, actions);
  const send = usePhoneSwitch(phone, 'canSend', actions, turnOff);
  const answer = usePhoneSwitch(phone, 'canAnswer', actions, turnOff);
  const startStop = usePhoneSwitch(phone, 'canStartStop', actions, turnOff);
  const needs = (key: PhoneSwitch) => {
    const missing = requirementKey(missingFor(phone, key));
    return missing ? t(missing) : undefined;
  };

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
      {/* The dialog says how its verification goes, so the row itself never waits. */}
      <PresenceSwitchRow
        label={
          <span className={styles.dangerLabel}>
            <ShieldAlert aria-hidden="true" />
            {t('settings.phone.canUseFullAccess')}
          </span>
        }
        description={t('settings.phone.fullAccessNote')}
        isSelected={phone.canUseFullAccess}
        presence={null}
        purpose="fullAccess"
        requirement={needs('canUseFullAccess')}
        onChange={(isOn) => (isOn ? setConfirming(true) : turnOff('canUseFullAccess'))}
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
        isOpen={isConfirming}
        onOpenChange={setConfirming}
      />
    </SettingsGroup>
  );
}
