import { CSS, DOCKERFILE, HTML, JSON_SPEC, MAKEFILE, SCSS, TOML, YAML } from './codeMarkup';
import {
  C,
  CSHARP,
  GO,
  JAVA,
  JS,
  KOTLIN,
  LUA,
  OBJC,
  PHP,
  POWERSHELL,
  PYTHON,
  RUBY,
  RUST,
  SCRIPT,
  SQL,
  SWIFT,
} from './codePrograms';
import type { LanguageSpec } from './codeRules';

export { GENERIC } from './codePrograms';
export type { Emit, LanguageSpec, Sink } from './codeRules';

// Every name a fence may give a language, and the rules it reads with.

const ALIASES: readonly (readonly [LanguageSpec, string])[] = [
  [JS, 'js jsx mjs cjs javascript ts tsx mts cts typescript'],
  [RUST, 'rust rs'],
  [PYTHON, 'python py python3 py3'],
  [GO, 'go golang'],
  [SWIFT, 'swift'],
  [KOTLIN, 'kotlin kt kts'],
  [JAVA, 'java'],
  [C, 'c h cpp cc cxx hpp hh hxx c++'],
  [CSHARP, 'cs csharp c#'],
  [OBJC, 'objc objective-c objectivec m mm'],
  [PHP, 'php'],
  [RUBY, 'ruby rb'],
  [LUA, 'lua'],
  [SQL, 'sql mysql postgres postgresql psql sqlite plsql'],
  [CSS, 'css'],
  [SCSS, 'scss sass less'],
  [HTML, 'html htm xhtml xml svg vue svelte plist'],
  [JSON_SPEC, 'json jsonc json5 jsonl ndjson'],
  [YAML, 'yaml yml'],
  [TOML, 'toml ini cfg conf properties env dotenv editorconfig'],
  [DOCKERFILE, 'dockerfile docker containerfile'],
  [MAKEFILE, 'makefile make mk mak'],
  [POWERSHELL, 'ps1 powershell pwsh psm1'],
  [SCRIPT, 'perl pl pm r elixir ex exs julia jl nim cmake'],
];

export const LANGUAGES: ReadonlyMap<string, LanguageSpec> = new Map(
  ALIASES.flatMap(([spec, names]) => names.split(' ').map((name) => [name, spec] as const)),
);
