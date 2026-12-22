import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { toApiError } from '@/ipc/errors';
import { useInstanceMutation } from '@/ipc/mutations';
import type { ApiError, InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { useIsFieldAskedFor } from '../accountSettingsNavigation';
import fields from '../fields.module.css';
import { LocaleField } from '../LocaleField';
import { awaitsTimezone, followsProxy } from '../proxyRegion';
import { useStartAccount } from '../startChoice/useStartAccount';
import { TimezoneField } from '../TimezoneField';
import styles from './EnvironmentSettings.module.css';
import sections from './sections.module.css';

/** Once whatever the element is in has finished coming in, as a sheet does. */
async function standsStill(element: Element): Promise<void> {
  const entering: Promise<unknown>[] = [];
  for (let each: Element | null = element; each; each = each.parentElement) {
    for (const animation of each.getAnimations()) entering.push(animation.finished);
  }
  await Promise.allSettled(entering);
}

/** The row to apply with comes in below the last field, often out of sight. */
function bringIntoView(row: HTMLElement | null): void {
  row?.scrollIntoView({ block: 'nearest' });
}

/** Regional settings of the account's Linux, Google Chrome inside it included. */
export function EnvironmentSettings({
  view,
  compact = false,
}: {
  view: InstanceView;
  /** Stacked fields for a popover, instead of rows in a settings group. */
  compact?: boolean;
}) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const starter = useStartAccount();
  const showError = useErrorToast();
  const { id, environment } = view.instance;
  const { state } = view.status;
  const current = {
    timezone: awaitsTimezone(view.instance) ? null : environment.timezone,
    locale: environment.locale,
  };
  const timezoneId = useId();
  const localeId = useId();
  const group = useRef<HTMLElement>(null);
  const [timezone, setTimezone] = useState(current.timezone);
  const [locale, setLocale] = useState(current.locale);
  const [error, setError] = useState<ApiError | null>(null);
  const [applied, setApplied] = useState(false);
  const mutation = useInstanceMutation('instance.update', {
    onSuccess: () => {
      setError(null);
      setApplied(true);
    },
    onError: (failure) => setError(toApiError(failure)),
  });
  useEffect(() => {
    setTimezone(current.timezone);
    setLocale(current.locale);
  }, [current.timezone, current.locale]);

  const isAskedFor = useIsFieldAskedFor('timezone');
  useEffect(() => {
    const target = group.current;
    if (!isAskedFor || !target) return;
    let isGone = false;
    target.scrollIntoView({ block: 'center' });
    // The list opens with the focus, and stays where the field was then.
    void standsStill(target).then(() => {
      if (!isGone) target.querySelector('input')?.focus({ preventScroll: true });
    });
    return () => {
      isGone = true;
    };
  }, [isAskedFor]);

  const changed = timezone !== current.timezone || locale !== current.locale;
  const stopsFollowing = followsProxy(view.instance)
    ? t('accountSettings.environmentEditor.stopsFollowing')
    : null;
  // No longer following, the account would start with a time zone nobody chose.
  const note =
    timezone === null ? t('accountSettings.environmentEditor.timezoneFirst') : stopsFollowing;
  // Not knowing the time zone is all that kept it from starting.
  const canStart =
    applied && state.kind === 'failed' && state.error.code === 'proxy_location_unknown';
  const edit = () => {
    setError(null);
    setApplied(false);
  };

  const timezoneField = (
    <TimezoneField
      aria-labelledby={compact ? undefined : timezoneId}
      value={timezone}
      placeholder={
        current.timezone === null ? t('accountSettings.environmentEditor.awaitsProxy') : undefined
      }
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
      isDisabled={!changed || timezone === null || mutation.isPending}
      isPending={mutation.isPending}
      onPress={() => mutation.mutate({ id, patch: { timezone, locale, followProxyRegion: false } })}
    >
      {t('common.apply')}
    </Button>
  );
  const start = (
    <Button
      size="small"
      variant="primary"
      onPress={() => {
        dialogs.close();
        starter.start(view, (failure) => showError(failure, { instanceId: id }));
      }}
    >
      {t('common.start')}
    </Button>
  );
  const notice = error && <ErrorNotice error={error} instanceId={id} />;
  const scope = t('accountSettings.environmentEditor.scope');

  if (compact) {
    return (
      <div className={styles.editor}>
        <p className={sections.applyNote}>{scope}</p>
        {timezoneField}
        {localeField}
        {changed && note && <p className={sections.applyNote}>{note}</p>}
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
      <SettingsGroup ref={group} title={t('accountSettings.environment')} description={scope}>
        <SettingsRow label={t('accountForm.timezone')} labelId={timezoneId}>
          {timezoneField}
        </SettingsRow>
        <SettingsRow label={t('accountForm.locale')} labelId={localeId}>
          {localeField}
        </SettingsRow>
        {(changed || applied || mutation.isPending) && (
          <SettingsRow>
            <div ref={bringIntoView} className={sections.applyRow}>
              {status || <span />}
              <span className={sections.applyButtons}>{canStart && !changed ? start : apply}</span>
            </div>
          </SettingsRow>
        )}
      </SettingsGroup>
      {notice}
    </>
  );
}
