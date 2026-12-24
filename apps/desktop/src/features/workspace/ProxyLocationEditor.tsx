import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { matchingLocationOverride } from '@/features/accounts/proxyRegion';
import { useInstanceUpdate } from '@/features/accounts/settings/useInstanceUpdate';
import { TimezoneField } from '@/features/accounts/TimezoneField';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { ProxyReport } from '@/ipc/proxyChecks';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { TextField } from '@/ui/TextField';
import styles from './ProxyCapsule.module.css';

export function ProxyLocationEditor({
  view,
  report,
}: {
  view: InstanceView;
  report: ProxyReport | undefined;
}) {
  const { t } = useTranslation();
  const update = useInstanceUpdate(view);
  const override = matchingLocationOverride(view.instance, report);
  const [editing, setEditing] = useState(false);
  const [country, setCountry] = useState('');
  const [countryCode, setCountryCode] = useState('');
  const [region, setRegion] = useState('');
  const [city, setCity] = useState('');
  const [timezone, setTimezone] = useState(view.instance.environment.timezone);
  const begin = () => {
    const place = override ?? report?.location;
    setCountry(place?.country ?? report?.country ?? '');
    setCountryCode(place?.countryCode ?? report?.country ?? '');
    setRegion(place?.region ?? '');
    setCity(place?.city ?? '');
    setTimezone(place?.timezone ?? view.instance.environment.timezone);
    update.clearError();
    setEditing(true);
  };
  const validCode = countryCode === '' || /^[A-Za-z]{2}$/u.test(countryCode);
  const valid = Boolean(
    report?.exitIp &&
      country.trim() &&
      city.trim() &&
      validCode &&
      country.length <= 100 &&
      region.length <= 100 &&
      city.length <= 100,
  );
  return (
    <div className={styles.correction}>
      {editing ? (
        <div className={styles.editor}>
          <h4>{t('workspace.geo.correctCity')}</h4>
          <p className={styles.note}>{t('workspace.geo.correctionHint')}</p>
          <div className={styles.fieldPair}>
            <TextField
              label={t('workspace.geo.country')}
              value={country}
              onChange={setCountry}
              isDisabled={update.isPending}
            />
            <TextField
              label={t('workspace.geo.countryCode')}
              value={countryCode}
              onChange={setCountryCode}
              isDisabled={update.isPending}
              errorMessage={validCode ? undefined : t('workspace.geo.invalidCode')}
            />
          </div>
          <div className={styles.fieldPair}>
            <TextField
              label={t('workspace.geo.region')}
              value={region}
              onChange={setRegion}
              isDisabled={update.isPending}
            />
            <TextField
              label={t('workspace.geo.city')}
              value={city}
              onChange={setCity}
              isDisabled={update.isPending}
            />
          </div>
          <TimezoneField
            value={timezone}
            onChange={setTimezone}
            isDisabled={update.isPending}
            description={t('workspace.geo.correctionZoneHint')}
          />
          <div className={styles.actions}>
            <Button
              size="small"
              variant="primary"
              isDisabled={!valid || update.isPending}
              isPending={update.isPending}
              onPress={() => {
                if (!report?.exitIp) return;
                // The address other sites see is known more often than the one Claude sees: a
                // correction made for it stays with it.
                const exitIp = override?.exitIp ?? report.exitIp;
                void update
                  .applyAsync({
                    proxyLocationOverride: {
                      kind: 'set',
                      value: {
                        exitIp,
                        country: country.trim(),
                        countryCode: countryCode.trim().toUpperCase() || null,
                        region: region.trim() || null,
                        city: city.trim(),
                        timezone,
                      },
                    },
                  })
                  .then(() => setEditing(false))
                  .catch(() => {});
              }}
            >
              {t('common.save')}
            </Button>
            <Button size="small" isDisabled={update.isPending} onPress={() => setEditing(false)}>
              {t('common.cancel')}
            </Button>
          </div>
          {update.error && <ErrorNotice error={update.error} instanceId={view.instance.id} />}
        </div>
      ) : (
        <div className={styles.actions}>
          <Button size="small" isDisabled={!report?.exitIp || update.isPending} onPress={begin}>
            {t('workspace.geo.correctCity')}
          </Button>
          {view.instance.proxyLocationOverride && (
            <Button
              size="small"
              isDisabled={update.isPending}
              onPress={() => update.apply({ proxyLocationOverride: { kind: 'auto' } })}
            >
              {t('workspace.geo.useEstimate')}
            </Button>
          )}
        </div>
      )}
      {!editing && update.error && (
        <ErrorNotice error={update.error} instanceId={view.instance.id} />
      )}
    </div>
  );
}
