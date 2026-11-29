// Node module hooks for `terminal.mjs`'s `loadMock`: the app's `@/` imports and extensionless
// paths, resolved as its bundler resolves them.
import { existsSync, statSync } from 'node:fs';
import { dirname, join, resolve as resolvePath } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const APP_SOURCE = resolvePath(dirname(fileURLToPath(import.meta.url)), '../../../../../apps/desktop/src');

const isFile = (path) => existsSync(path) && statSync(path).isFile();

export async function resolve(specifier, context, next) {
  const appPath = specifier.startsWith('@/') ? join(APP_SOURCE, specifier.slice(2)) : null;
  const isRelative = specifier.startsWith('.') && context.parentURL?.startsWith('file:');
  const base = appPath ?? (isRelative ? fileURLToPath(new URL(specifier, context.parentURL)) : null);
  if (base) {
    const found = [base, `${base}.ts`, join(base, 'index.ts')].find(isFile);
    if (found) return next(pathToFileURL(found).href, context);
  }
  return next(specifier, context);
}
