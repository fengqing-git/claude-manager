import { describe, expect, it, vi } from 'vitest';
import type { ProxyReport } from '@/ipc/proxyChecks';
import { sampleInstance } from '@/test/fixtures';
import {
  awaitsTimezone,
  environmentForNewAccount,
  environmentForProxy,
  followsProxy,
  matchingLocationOverride,
} from './proxyRegion';
import { timezoneForRegion, usualTimezone } from './regionDefaults';

const report: ProxyReport = {
  state: 'healthy',
  exitIp: '198.51.100.138',
  country: 'US',
  latencyMs: 1,
  checkedAt: null,
  error: null,
  location: {
    country: 'United States',
    countryCode: 'US',
    region: 'California',
    city: 'Los Angeles',
    timezone: 'America/Los_Angeles',
    source: 'ipwho.is',
  },
};

describe('proxy region selection', () => {
  it('uses the actual exit time zone and never guesses Los Angeles from US alone', () => {
    const view = structuredClone(sampleInstance('work'));
    view.instance.environment.timezone = 'America/Chicago';
    expect(timezoneForRegion('US', 'America/Chicago')).toBe('America/Chicago');
    expect(timezoneForRegion('CA', 'America/Vancouver')).toBe('America/Vancouver');
    expect(environmentForProxy(view, report)).toEqual({
      timezone: 'America/Los_Angeles',
      locale: 'en_US.UTF-8',
    });
    expect(environmentForProxy(view, { ...report, location: null }).timezone).toBe(
      'America/Chicago',
    );
  });

  it('replaces a time zone from elsewhere once the exit’s country is known', () => {
    // An account that started on UTC, or on this computer's own zone in an older version.
    expect(timezoneForRegion('US', 'UTC')).toBe('America/New_York');
    expect(timezoneForRegion('US', 'Asia/Taipei')).toBe('America/New_York');
    expect(timezoneForRegion('JP', 'Asia/Taipei')).toBe('Asia/Tokyo');
    // One of the country's own stays, however it is spelled.
    expect(timezoneForRegion('US', 'America/Indiana/Indianapolis')).toBe(
      'America/Indiana/Indianapolis',
    );
    expect(timezoneForRegion(null, 'Asia/Taipei')).toBe('Asia/Taipei');
  });

  it('takes no neighbour’s time zone for the country’s own, though they share a name', () => {
    expect(timezoneForRegion('US', 'America/Toronto')).toBe('America/New_York');
    expect(timezoneForRegion('CA', 'America/New_York')).toBe('America/Toronto');
    expect(timezoneForRegion('FR', 'Europe/Berlin')).toBe('Europe/Paris');
  });

  it('knows a country’s own by both names, without asking the engine for the other one', () => {
    // The web view on a Mac gives back whichever name it was given.
    const asked = vi.spyOn(Intl.DateTimeFormat.prototype, 'resolvedOptions');
    for (const [region, today, old] of [
      ['US', 'America/Indiana/Indianapolis', 'America/Indianapolis'],
      ['US', 'America/Kentucky/Louisville', 'America/Louisville'],
      ['CA', 'America/Atikokan', 'America/Coral_Harbour'],
    ] as const) {
      expect(timezoneForRegion(region, today)).toBe(today);
      expect(timezoneForRegion(region, old)).toBe(old);
    }
    expect(asked).not.toHaveBeenCalled();
    asked.mockRestore();
  });

  it('does without a time zone the web view does not know', () => {
    expect(timezoneForRegion('US', 'Nowhere/Land')).toBe('America/New_York');
    expect(timezoneForRegion('US', 'America/Chicago', 'Nowhere/Land')).toBe('America/Chicago');
    expect(timezoneForRegion(null, 'Nowhere/Land')).toBe('Nowhere/Land');
  });

  it('starts a new account where its proxy comes out, never on this computer’s time zone', () => {
    expect(environmentForNewAccount(report)).toEqual({
      timezone: 'America/Los_Angeles',
      locale: 'en_US.UTF-8',
      gap: null,
      country: 'US',
    });
    const countryOnly = { ...report, location: null };
    expect(environmentForNewAccount(countryOnly)).toMatchObject({
      timezone: 'America/New_York',
      gap: 'zone',
    });
    expect(environmentForNewAccount({ ...countryOnly, country: 'JP' })).toMatchObject({
      timezone: 'Asia/Tokyo',
      locale: 'ja_JP.UTF-8',
      gap: null,
    });
    // Nothing stands in for a place nobody knows: the account asks as it first starts.
    for (const unknown of [undefined, { ...countryOnly, country: null }]) {
      expect(environmentForNewAccount(unknown)).toEqual({
        timezone: null,
        locale: null,
        gap: 'country',
        country: null,
      });
    }
  });

  it('follows for an account that never said, and waits until its proxy has told', () => {
    const { instance } = sampleInstance('work');
    const undecided = { ...instance, followProxyRegion: undefined, isTimezoneSettled: false };
    expect(followsProxy(undecided)).toBe(true);
    expect(awaitsTimezone(undecided)).toBe(true);
    expect(awaitsTimezone({ ...undecided, isTimezoneSettled: true })).toBe(false);
    const chosen = { ...instance, followProxyRegion: false, isTimezoneSettled: true };
    expect(followsProxy(chosen)).toBe(false);
    expect(awaitsTimezone(chosen)).toBe(false);
  });

  it('knows the time zone of countries by names Linux has', () => {
    expect(usualTimezone('it')).toEqual({ timezone: 'Europe/Rome', isGuess: false });
    expect(usualTimezone('IN')).toEqual({ timezone: 'Asia/Kolkata', isGuess: false });
    expect(usualTimezone('AU')).toEqual({ timezone: 'Australia/Sydney', isGuess: true });
    expect(usualTimezone('XX')).toBeNull();
    // The web view still spells these the old way; Debian no longer has those files.
    const dropped = /Calcutta|Saigon|Rangoon|Katmandu|Asmera|Faeroe|Kiev$|Godthab/;
    for (const region of ['IN', 'VN', 'MM', 'NP', 'ER', 'FO', 'UA', 'GL']) {
      expect(usualTimezone(region)?.timezone).not.toMatch(dropped);
    }
  });

  it('honors a city correction only for the confirmed matching public exit IP', () => {
    const view = structuredClone(sampleInstance('work'));
    view.instance.proxyLocationOverride = {
      exitIp: report.exitIp ?? '',
      country: 'United States',
      countryCode: 'US',
      region: 'Illinois',
      city: 'Chicago',
      timezone: 'America/Chicago',
    };
    expect(environmentForProxy(view, report).timezone).toBe('America/Chicago');
    expect(
      matchingLocationOverride(view.instance, { ...report, exitIp: '203.0.113.1' }),
    ).toBeNull();
    expect(environmentForProxy(view, { ...report, exitIp: '203.0.113.1' }).timezone).toBe(
      'America/Los_Angeles',
    );
  });

  describe('when other sites see another address than Claude', () => {
    const others = '198.51.100.139';
    const twofold: ProxyReport = { ...report, othersIp: others };
    const correctedAt = (exitIp: string) => {
      const view = structuredClone(sampleInstance('work'));
      view.instance.proxyLocationOverride = {
        exitIp,
        country: 'Germany',
        countryCode: 'DE',
        region: null,
        city: 'Berlin',
        timezone: 'Europe/Berlin',
      };
      return view;
    };
    const germany = { timezone: 'Europe/Berlin', locale: 'de_DE.UTF-8' };
    const california = { timezone: 'America/Los_Angeles', locale: 'en_US.UTF-8' };

    it.each([
      ['Claude sees', '198.51.100.138'],
      ['other sites see', others],
    ])('honors a correction of the address %s', (_, exitIp) => {
      const view = correctedAt(exitIp);
      expect(matchingLocationOverride(view.instance, twofold)?.city).toBe('Berlin');
      expect(environmentForProxy(view, twofold)).toEqual(germany);
    });

    it('leaves out a correction of neither address', () => {
      const view = correctedAt('203.0.113.1');
      expect(matchingLocationOverride(view.instance, twofold)).toBeNull();
      expect(environmentForProxy(view, twofold)).toEqual(california);
    });

    it('goes by the one address that an older background service tells', () => {
      const known = correctedAt('198.51.100.138');
      expect(matchingLocationOverride(known.instance, report)?.city).toBe('Berlin');
      expect(matchingLocationOverride(correctedAt(others).instance, report)).toBeNull();
    });
  });
});
