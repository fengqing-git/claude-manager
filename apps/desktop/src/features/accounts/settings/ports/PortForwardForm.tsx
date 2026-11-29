import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { PortForward, PortInterface } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { NumberField } from '@/ui/NumberField';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import fields from '../../fields.module.css';
import sections from '../sections.module.css';

export interface PortDraft {
  bindAddress: string;
  hostPort: number;
  guestPort: number;
}

const LOCALHOST = '127.0.0.1';

/** Adds a rule, or edits one: who may connect, and which port leads to which. */
export function PortForwardForm({
  rule,
  interfaces,
  interfacesFailed,
  pending,
  onSave,
  onCancel,
}: {
  rule?: PortForward;
  interfaces: PortInterface[];
  /** The Mac's network addresses couldn't be read, so only this Mac can be offered. */
  interfacesFailed?: boolean;
  pending: boolean;
  onSave: (draft: PortDraft) => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const scopeId = useId();
  const hostId = useId();
  const guestId = useId();
  const [bindAddress, setBindAddress] = useState(rule?.bindAddress ?? LOCALHOST);
  const [hostPort, setHostPort] = useState(rule?.hostPort ?? 3000);
  const [guestPort, setGuestPort] = useState(rule?.guestPort ?? 3000);
  const addresses = interfaces.filter((entry) => entry.address !== LOCALHOST);
  const available =
    bindAddress === LOCALHOST || addresses.some((entry) => entry.address === bindAddress);
  const validPort = (value: number) => Number.isInteger(value) && value >= 1 && value <= 65535;
  const canSave = available && validPort(hostPort) && validPort(guestPort);
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (canSave) onSave({ bindAddress, hostPort, guestPort });
      }}
    >
      <SettingsGroup title={t(rule ? 'ports.editTitle' : 'ports.addTitle')}>
        <SettingsRow
          label={t('ports.scope')}
          labelId={scopeId}
          description={
            bindAddress !== LOCALHOST
              ? t('ports.lanWarning')
              : interfacesFailed
                ? t('ports.interfacesFailed')
                : undefined
          }
        >
          <Select
            aria-labelledby={scopeId}
            value={bindAddress}
            onChange={setBindAddress}
            isDisabled={pending}
            className={fields.control}
          >
            <SelectItem id={LOCALHOST}>{t('ports.local')}</SelectItem>
            {addresses.map((entry) => (
              <SelectItem
                key={entry.address}
                id={entry.address}
                textValue={entry.address}
                detail={entry.name}
              >
                {entry.address}
              </SelectItem>
            ))}
            {!available && (
              <SelectItem id={bindAddress} isDisabled>
                {t('ports.unavailableAddress', { address: bindAddress })}
              </SelectItem>
            )}
          </Select>
        </SettingsRow>
        <SettingsRow label={t('ports.hostPort')} labelId={hostId}>
          <NumberField
            aria-labelledby={hostId}
            value={hostPort}
            onChange={setHostPort}
            minValue={1}
            maxValue={65535}
            formatOptions={{ useGrouping: false }}
            isRequired
            isDisabled={pending}
            className={fields.narrowControl}
          />
        </SettingsRow>
        <SettingsRow label={t('ports.guestPort')} labelId={guestId}>
          <NumberField
            aria-labelledby={guestId}
            value={guestPort}
            onChange={setGuestPort}
            minValue={1}
            maxValue={65535}
            formatOptions={{ useGrouping: false }}
            isRequired
            isDisabled={pending}
            className={fields.narrowControl}
          />
        </SettingsRow>
        <SettingsRow>
          <div className={sections.applyRow}>
            <span />
            <span className={sections.applyButtons}>
              <Button size="small" variant="plain" onPress={onCancel} isDisabled={pending}>
                {t('common.cancel')}
              </Button>
              <Button
                size="small"
                type="submit"
                variant="primary"
                isPending={pending}
                isDisabled={!canSave}
              >
                {t(rule ? 'ports.save' : 'ports.add')}
              </Button>
            </span>
          </div>
        </SettingsRow>
      </SettingsGroup>
    </form>
  );
}
