import { describe, expect, it } from 'vitest';
import type { ProxyReport } from '@/ipc/proxyChecks';
import { sampleInstance } from '@/test/fixtures';
import { environmentForProxy, matchingLocationOverride } from './proxyRegion';
import { timezoneForRegion } from './regionDefaults';

const report: ProxyReport = {
  state: 'healthy',
  exitIp: '216.36.124.138',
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
});
