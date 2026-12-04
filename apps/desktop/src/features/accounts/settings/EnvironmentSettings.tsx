import { useEffect, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { getUiPreferences, setUiPreferences, useUiPreferences } from '@/app/uiPreferences';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useInstanceMutation } from '@/ipc/mutations';
import type { ApiError, InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { useGuestBrowser } from '../browser/guestBrowser';
import fields from '../fields.module.css';
import { LocaleField } from '../LocaleField';
import { waitForProxyRegionUpdates } from '../proxyRegionUpdates';
import { TimezoneField } from '../TimezoneField';
import styles from './EnvironmentSettings.module.css';
import sections from './sections.module.css';

/**
 * Regional settings are shared by Linux and the account browser; with the team browser there is
 * only Linux.
 */
export function EnvironmentSettings({
  view,
  compact = false,
}: {
  view: InstanceView;
  /** Stacked fields for a popover, instead of rows in a settings group. */
  compact?: boolean;
}) {
  const { t } = useTranslation();
  const { id, environment } = view.instance;
  const { followProxyRegion } = useUiPreferences();
  const timezoneId = useId();
  const localeId = useId();
  const [timezone, setTimezone] = useState(environment.timezone);
  const [locale, setLocale] = useState(environment.locale);
  const [error, setError] = useState<ApiError | null>(null);
  const [applied, setApplied] = useState(false);
  const mutation = useInstanceMutation('instance.update', {
    onMutate: async () => {
      setUiPreferences({
        followProxyRegion: { ...getUiPreferences().followProxyRegion, [id]: false },
      });
      await waitForProxyRegionUpdates(id);
    },
    onSuccess: () => {
      setError(null);
      setApplied(true);
    },
    onError: (failure) => setError(toApiError(failure)),
  });
  useEffect(() => {
    setTimezone(environment.timezone);
    setLocale(environment.locale);
  }, [environment.timezone, environment.locale]);

  const changed = timezone !== environment.timezone || locale !== environment.locale;
  const note = followProxyRegion[id] ? t('accountSettings.environmentEditor.stopsFollowing') : null;
  const edit = () => {
    setError(null);
    setApplied(false);
  };

  const timezoneField = (
    <TimezoneField
      aria-labelledby={compact ? undefined : timezoneId}
      value={timezone}
      isDisabled={mutation.isPending}
      className={compact ? undefined : fields.control}
      onChange={(value) => {
        setTimezone(value);
        edit();
      }}
    />
  );
  const localeField = (
    <LocaleField
      aria-labelledby={compact ? undefined : localeId}
      value={locale}
      isDisabled={mutation.isPending}
      className={compact ? undefined : fields.control}
      onChange={(value) => {
        setLocale(value);
        edit();
      }}
    />
  );
  const status = applied ? (
    <span className={sections.applyNote} data-tone="ok" role="status">
      {t('accountSettings.environmentEditor.applied')}
    </span>
  ) : (
    note && <span className={sections.applyNote}>{note}</span>
  );
  const apply = (
    <Button
      size="small"
      variant="primary"
      isDisabled={!changed || mutation.isPending}
      isPending={mutation.isPending}
      onPress={() => mutation.mutate({ id, patch: { timezone, locale } })}
    >
      {t('common.apply')}
    </Button>
  );
  const notice = error && <ErrorNotice error={error} instanceId={id} />;
  const isGuest = useGuestBrowser();
  const scope = t(
    isGuest
      ? 'accountSettings.environmentEditor.scopeGuest'
      : 'accountSettings.environmentEditor.scope',
  );
  const restartNote = isGuest ? null : t('accountSettings.environmentEditor.browserRestart');

  if (compact) {
    return (
      <div className={styles.editor}>
        <p className={sections.applyNote}>{scope}</p>
        {timezoneField}
        {localeField}
        {changed && note && <p className={sections.applyNote}>{note}</p>}
        {changed && restartNote && <p className={sections.applyNote}>{restartNote}</p>}
        <div className={styles.actions}>
          {apply}
          {applied && status}
        </div>
        {notice}
      </div>
    );
  }

  return (
    <>
      <SettingsGroup
        title={t('accountSettings.environment')}
        description={scope}
        footer={restartNote}
      >
        <SettingsRow label={t('accountForm.timezone')} labelId={timezoneId}>
          {timezoneField}
        </SettingsRow>
        <SettingsRow label={t('accountForm.locale')} labelId={localeId}>
          {localeField}
        </SettingsRow>
        {(changed || applied || mutation.isPending) && (
          <SettingsRow>
            <div className={sections.applyRow}>
              {status || <span />}
              <span className={sections.applyButtons}>{apply}</span>
            </div>
          </SettingsRow>
        )}
      </SettingsGroup>
      {notice}
    </>
  );
}
