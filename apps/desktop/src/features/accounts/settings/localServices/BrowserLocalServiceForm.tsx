import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { BrowserLocalService, BrowserLocalServiceTarget } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { NumberField } from '@/ui/NumberField';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import fields from '../../fields.module.css';
import sections from '../sections.module.css';

export function BrowserLocalServiceForm({
  rules,
  pending,
  onSave,
  onCancel,
}: {
  rules: BrowserLocalService[];
  pending: boolean;
  onSave: (target: BrowserLocalServiceTarget, port: number) => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const targetId = useId();
  const portId = useId();
  const [target, setTarget] = useState<BrowserLocalServiceTarget>('guest');
  const [port, setPort] = useState(3000);
  const duplicate = rules.some((rule) => rule.target === target && rule.port === port);
  const valid = Number.isInteger(port) && port >= 1 && port <= 65535 && !duplicate;
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (!pending && valid) onSave(target, port);
      }}
    >
      <SettingsGroup title={t('browserLocalServices.addTitle')}>
        <SettingsRow label={t('browserLocalServices.target')} labelId={targetId}>
          <Select
            aria-labelledby={targetId}
            value={target}
            onChange={setTarget}
            isDisabled={pending}
            className={fields.control}
          >
            <SelectItem id="guest">{t('browserLocalServices.guest')}</SelectItem>
            <SelectItem id="host">{t('browserLocalServices.host')}</SelectItem>
          </Select>
        </SettingsRow>
        <SettingsRow
          label={t('browserLocalServices.port')}
          labelId={portId}
          description={t(`browserLocalServices.${target}Address`)}
        >
          <NumberField
            aria-labelledby={portId}
            value={port}
            onChange={setPort}
            minValue={1}
            maxValue={65535}
            formatOptions={{ useGrouping: false }}
            isRequired
            isDisabled={pending}
            errorMessage={duplicate ? t('browserLocalServices.duplicate') : undefined}
            className={fields.narrowControl}
          />
        </SettingsRow>
        <SettingsRow>
          <div className={sections.applyRow}>
            <span className={sections.applyNote}>{t('browserLocalServices.exactPort')}</span>
            <span className={sections.applyButtons}>
              <Button size="small" variant="plain" onPress={onCancel} isDisabled={pending}>
                {t('common.cancel')}
              </Button>
              <Button
                size="small"
                type="submit"
                variant="primary"
                isPending={pending}
                isDisabled={!valid}
              >
                {t('browserLocalServices.allow')}
              </Button>
            </span>
          </div>
        </SettingsRow>
      </SettingsGroup>
    </form>
  );
}
