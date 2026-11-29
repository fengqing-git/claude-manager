// The app's copy of dispatch's defaults against the one table the daemon keeps
// (`crates/cm-proto/tests/fixtures/dispatch_defaults.json`), and what a daemon older than
// dispatch, which sends no policy, no kinds and no profiles, is taken to mean.
// The app's types leave Node out (`tsconfig.json`): what this needs of it comes in untyped.
// @ts-expect-error
import { readFileSync } from 'node:fs';
// @ts-expect-error
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  CLASS_DEFAULTS,
  DEFAULT_POLICY,
  kindsOf,
  PRESET_KINDS,
  PRESETS,
  PROFILE_CLASSES,
  policyOf,
  RELATED_KINDS,
  seatProfile,
  WORK_KINDS,
} from './defaults';

// Vitest runs in the app's folder.
// @ts-expect-error
const HERE: string = process.cwd();
const FIXTURE = resolve(HERE, '../../crates/cm-proto/tests/fixtures/dispatch_defaults.json');

describe('dispatch’s defaults', () => {
  it('are the daemon’s', () => {
    const fixture = JSON.parse(readFileSync(FIXTURE, 'utf8'));
    expect({
      classes: PROFILE_CLASSES.map((one) => ({
        class: one,
        strengths: [...CLASS_DEFAULTS[one].strengths],
        cost: CLASS_DEFAULTS[one].cost,
      })),
      presetKinds: PRESETS.map((preset) => ({ preset, kinds: [...PRESET_KINDS[preset]] })),
      related: WORK_KINDS.map((kind) => ({ kind, related: [...RELATED_KINDS[kind]] })),
      policy: DEFAULT_POLICY,
    }).toEqual(fixture);
  });

  it('give every kind to exactly one preset role, and none to 監工', () => {
    for (const kind of WORK_KINDS) {
      expect(PRESETS.filter((preset) => PRESET_KINDS[preset].includes(kind))).toHaveLength(1);
    }
    expect(PRESET_KINDS.lead).toEqual([]);
  });
});

describe('a daemon older than dispatch', () => {
  it('routes by the default policy, and a newer one by what it says', () => {
    expect(policyOf({})).toEqual(DEFAULT_POLICY);
    expect(policyOf({ dispatch: { ...DEFAULT_POLICY, cost: 'saving', maxRunning: 4 } })).toEqual({
      ...DEFAULT_POLICY,
      cost: 'saving',
      maxRunning: 4,
    });
  });

  it('gives a preset role its preset’s kinds, a role the person added none', () => {
    expect(kindsOf({ preset: 'coding' })).toEqual(PRESET_KINDS.coding);
    expect(kindsOf({})).toEqual([]);
    expect(kindsOf({ preset: 'coding', kinds: ['algorithm'], hasOwnKinds: true })).toEqual([
      'algorithm',
    ]);
    // The person's own empty list comes without `kinds`.
    expect(kindsOf({ preset: 'coding', hasOwnKinds: true })).toEqual([]);
  });

  it('scores a member by its kind and model, an unknown Claude model as Opus', () => {
    const account = seatProfile({ account: 'a' }, undefined, { engine: 'claude' }, undefined);
    expect(account).toMatchObject({ class: 'claude_opus', cost: 'high', isCustom: false });
    const sonnet = seatProfile({ account: 'a' }, undefined, { engine: 'claude' }, 'sonnet');
    expect(sonnet).toMatchObject({ class: 'claude_sonnet', cost: 'medium' });
    const codex = seatProfile(
      { agent: 'c' },
      undefined,
      { engine: 'codex', model: 'gpt-5.5' },
      undefined,
    );
    expect(codex.strengths).toEqual(['algorithm', 'performance', 'backend', 'systems']);
  });
});

describe('a member’s profile in a role', () => {
  it('follows the assignment’s model unless the person set strengths or cost', () => {
    const stored = {
      worker: { account: 'a' },
      name: 'Research',
      engine: 'claude' as const,
      class: 'claude_opus' as const,
      strengths: ['performance' as const],
      cost: 'high' as const,
      runsOn: 'linux' as const,
      platforms: ['linux' as const],
      custom: { strengths: ['performance' as const] },
    };
    const haiku = seatProfile(stored.worker, stored, { engine: 'claude' }, 'haiku');
    expect(haiku).toEqual({
      engine: 'claude',
      class: 'claude_haiku',
      strengths: ['performance'],
      cost: 'low',
      isCustom: true,
    });
  });
});
