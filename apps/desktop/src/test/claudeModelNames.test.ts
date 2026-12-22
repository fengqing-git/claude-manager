// What a model is called is worked out here and in the daemon (`claude_model_name` of cm-proto) by
// the same rule: one fixture holds both to it.
// The app's types leave Node out (`tsconfig.json`): what this needs of it comes in untyped.
// @ts-expect-error
import { readFileSync } from 'node:fs';
// @ts-expect-error
import { resolve } from 'node:path';
import { expect, it } from 'vitest';
import { modelName } from '@/features/claudeChat/modelCatalog';

// Vitest runs in the app's folder.
// @ts-expect-error
const PROTO = resolve(process.cwd(), '../../crates/cm-proto');
const NAMES = resolve(PROTO, 'tests/fixtures/claude_model_names.json');
const cases = JSON.parse(readFileSync(NAMES, 'utf8')) as [id: string, name: string | null][];

it.each(cases)('calls %j %j', (id, name) => {
  expect(modelName(id)).toBe(name);
});
