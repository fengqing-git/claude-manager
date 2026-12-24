import type { ProxyReport } from '@/ipc/proxyChecks';
import type { Instance, InstanceView } from '@/ipc/types';
import {
  DEFAULT_LOCALE,
  isTimezone,
  localeForRegion,
  timezoneForRegion,
  usualTimezone,
} from './regionDefaults';

/**
 * Whether the background service gives the account the time zone and language of where its proxy
 * comes out. It does so too for one from an older version that has not said.
 */
export function followsProxy(instance: Instance): boolean {
  return instance.followProxyRegion !== false;
}

/**
 * The account starts only once its proxy has told where it comes out. Until then the time zone
 * it has stands for nothing, and nobody should read it as the account's.
 */
export function awaitsTimezone(instance: Instance): boolean {
  return followsProxy(instance) && !instance.isTimezoneSettled;
}

/**
 * The person's correction, when it is of this exit. Other sites may see another address of it than
 * Claude does, and the background service goes by a correction of either.
 */
export function matchingLocationOverride(instance: Instance, report: ProxyReport | undefined) {
  const override = instance.proxyLocationOverride;
  if (!override || !report?.exitIp) return null;
  const isOfThisExit = override.exitIp === report.exitIp || override.exitIp === report.othersIp;
  return isOfThisExit ? override : null;
}

/** The background service's rule for an account that follows its proxy, for the sample data. */
export function environmentForProxy(view: InstanceView, report: ProxyReport | undefined) {
  const override = matchingLocationOverride(view.instance, report);
  const country = override?.countryCode ?? report?.location?.countryCode ?? report?.country ?? null;
  return {
    timezone: timezoneForRegion(
      country,
      view.instance.environment.timezone,
      override?.timezone ?? report?.location?.timezone,
    ),
    locale: localeForRegion(country, view.instance.environment.locale),
  };
}

export interface ExitEnvironment {
  /** Null while nothing tells it: the account waits for its proxy as it first starts. */
  timezone: string | null;
  locale: string | null;
  /** How sure the time zone is: only the exit's country is known, or not even that. */
  gap: 'zone' | 'country' | null;
  country: string | null;
}

/** What a new account that follows its proxy starts with, from where the proxy comes out. */
export function environmentForNewAccount(report: ProxyReport | undefined): ExitEnvironment {
  const country = report?.location?.countryCode ?? report?.country ?? null;
  const locale = country && localeForRegion(country, DEFAULT_LOCALE);
  const measured = report?.location?.timezone;
  if (measured && isTimezone(measured)) return { timezone: measured, locale, gap: null, country };
  const usual = country ? usualTimezone(country) : null;
  if (!usual) return { timezone: null, locale, gap: 'country', country };
  return { timezone: usual.timezone, locale, gap: usual.isGuess ? 'zone' : null, country };
}

export function localeParts(locale: string) {
  const [name = ''] = locale.split('.');
  const [language = '', country = ''] = name.split('_');
  return { language, country };
}
