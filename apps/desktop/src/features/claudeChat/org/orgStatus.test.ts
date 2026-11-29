import { describe, expect, it } from 'vitest';
import {
  EMPTY_ORG_STATUS,
  isSeatedByOrg,
  needsOrgSetup,
  type OrgStatus,
  type PluginTier,
} from './orgStatus';

const org = (over: Partial<OrgStatus>): OrgStatus => ({ ...EMPTY_ORG_STATUS, ...over });
const OTHER_TIERS: readonly (PluginTier | null)[] = ['prepend', 'append', 'builtin', null];

describe('an organization status nothing has reported to', () => {
  it('knows nothing, and takes claude to be handed the plugin', () => {
    expect(EMPTY_ORG_STATUS).toEqual({
      pluginVersion: null,
      tier: null,
      isManaged: null,
      marketplace: null,
      usesPluginDir: true,
      hasSkippedPrompt: false,
    });
  });

  it('asks nothing of an administrator', () => {
    expect(needsOrgSetup(EMPTY_ORG_STATUS)).toBe(false);
    expect(isSeatedByOrg(EMPTY_ORG_STATUS)).toBe(false);
  });
});

describe('needsOrgSetup', () => {
  it('holds in the user tier of a managed session', () => {
    expect(needsOrgSetup(org({ tier: 'user', isManaged: true }))).toBe(true);
  });

  it('holds in the user tier once a prompt was skipped, whatever the session says of itself', () => {
    for (const isManaged of [true, false, null]) {
      expect(
        needsOrgSetup(org({ tier: 'user', isManaged, hasSkippedPrompt: true })),
        String(isManaged),
      ).toBe(true);
    }
  });

  it('does not hold in the user tier with nothing against it', () => {
    for (const isManaged of [false, null]) {
      expect(needsOrgSetup(org({ tier: 'user', isManaged })), String(isManaged)).toBe(false);
    }
  });

  it('does not hold outside the user tier, managed and skipped or not', () => {
    for (const tier of OTHER_TIERS) {
      expect(
        needsOrgSetup(org({ tier, isManaged: true, hasSkippedPrompt: true })),
        String(tier),
      ).toBe(false);
    }
  });
});

describe('isSeatedByOrg', () => {
  it('holds where an organization orders the plugin, before or after the rest', () => {
    expect(isSeatedByOrg(org({ tier: 'prepend' }))).toBe(true);
    expect(isSeatedByOrg(org({ tier: 'append' }))).toBe(true);
  });

  it('does not hold in the other tiers, or before the plugin has said where it sits', () => {
    for (const tier of ['user', 'builtin', null] as const) {
      expect(isSeatedByOrg(org({ tier, isManaged: true })), String(tier)).toBe(false);
    }
  });

  it('goes by the tier alone, not by how claude was started', () => {
    expect(isSeatedByOrg(org({ tier: 'user', usesPluginDir: false }))).toBe(false);
    expect(isSeatedByOrg(org({ tier: 'prepend', usesPluginDir: true }))).toBe(true);
  });
});
