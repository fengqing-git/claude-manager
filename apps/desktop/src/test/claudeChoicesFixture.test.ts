// The Claude Code models and efforts the app offers for a role's default and an account's own
// in a role, for the daemon to check what it is given against
// (`crates/cm-proto/src/claude_choices.rs`). `CM_WRITE_CHOICE_FIXTURES=1` writes the file;
// otherwise this checks it is current.
// The app's types leave Node out (`tsconfig.json`): what this needs of it comes in untyped.
// @ts-expect-error
import { readFileSync, writeFileSync } from 'node:fs';
// @ts-expect-error
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { EFFORTS } from '@/features/claudeChat/modelCatalog';
import { ROLE_MODELS } from '@/features/teams/settings/roles/roleLine';

// Vitest runs in the app's folder.
// @ts-expect-error
const FIXTURE = resolve(process.cwd(), '../../crates/cm-proto/tests/fixtures/claude_choices.json');

describe('the Claude Code choices the daemon checks', () => {
  it('are the ones the app offers', () => {
    const made = `${JSON.stringify(
      { models: ROLE_MODELS.map((model) => model.value), efforts: [...EFFORTS] },
      null,
      2,
    )}\n`;
    // @ts-expect-error
    if (process.env.CM_WRITE_CHOICE_FIXTURES === '1') writeFileSync(FIXTURE, made);
    expect(readFileSync(FIXTURE, 'utf8')).toBe(made);
  });
});
