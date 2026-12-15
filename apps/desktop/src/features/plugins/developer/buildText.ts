import type { TFunction } from 'i18next';
import type { DevBuild, DevBuildStep, DevProblem } from '@/ipc/types';

/** The tools `cm-plugin` builds with (`crates/cm-plugin-cli/src/toolchain.rs`). */
export const TOOLCHAIN = { rust: '1.100.1', target: 'wasm32-wasip3', node: 20, npm: 7 } as const;

export const BUILD_STEPS: readonly DevBuildStep[] = ['check', 'fetch', 'build', 'pack', 'install'];

/** The failures the app says in its own words; any other code reads as a plain failure. */
const KNOWN = [
  'rust_missing',
  'rust_toolchain_missing',
  'rust_version',
  'rust_target_missing',
  'node_missing',
  'node_version',
  'npm_missing',
  'npm_version',
  'tool_version',
  'sdk_not_found',
  'cm_plugin_missing',
  'native_unsupported',
  'official_only',
  'not_a_plugin',
  'build_failed',
  'typecheck_failed',
  'componentize_failed',
  'install_failed',
] as const;

type KnownCode = (typeof KNOWN)[number];

/** Tools on the developer's own computer, which the app never downloads for them. */
const TOOLS = new Set<string>([
  'rust_missing',
  'rust_toolchain_missing',
  'rust_version',
  'rust_target_missing',
  'node_missing',
  'node_version',
  'npm_missing',
  'npm_version',
  'tool_version',
]);

const INSTALL_RUST = `rustup toolchain install ${TOOLCHAIN.rust} --target ${TOOLCHAIN.target}`;

const COMMANDS: Partial<Record<KnownCode, string>> = {
  rust_missing: INSTALL_RUST,
  rust_toolchain_missing: INSTALL_RUST,
  rust_version: INSTALL_RUST,
  rust_target_missing: `rustup target add ${TOOLCHAIN.target} --toolchain ${TOOLCHAIN.rust}`,
};

export interface BuildHeadline {
  /** What went wrong. */
  title: string;
  /** How to fix it. */
  hint: string;
  /** A command that fixes it, to copy into a terminal. */
  command: string | null;
  /** A missing or wrong tool, which the developer installs themselves. */
  isTool: boolean;
  /** The app explains it in its own words, so the tools' message is a detail. */
  isKnown: boolean;
}

function isKnown(code: string): code is KnownCode {
  return (KNOWN as readonly string[]).includes(code);
}

/** Why a build stopped, in the app's words: the tools' own message follows it. */
export function buildHeadline(error: DevProblem | null, t: TFunction): BuildHeadline {
  const code = error && isKnown(error.code) ? error.code : 'generic';
  const values = { ...TOOLCHAIN };
  return {
    title: t(`developer.failure.${code}.title`, values),
    hint: t(`developer.failure.${code}.hint`, values),
    command: code === 'generic' ? null : (COMMANDS[code] ?? null),
    isTool: TOOLS.has(code),
    isKnown: code !== 'generic',
  };
}

/**
 * The build log to show. A failure the app explains itself keeps the tools' message there, at
 * the top unless the log says it already, instead of repeating it under the app's words.
 */
export function failureLog(
  build: Pick<DevBuild, 'error' | 'log'>,
  explained: boolean,
): string | null {
  const message = explained ? build.error?.message : undefined;
  if (!message) return build.log;
  if (!build.log) return message;
  return build.log.includes(message) ? build.log : `${message}\n\n${build.log}`;
}

/** What the build found besides the main failure, which the headline already says. */
export function otherProblems(build: Pick<DevBuild, 'problems' | 'error'>): DevProblem[] {
  const main = build.error;
  if (!main) return build.problems;
  return build.problems.filter(
    (problem) =>
      problem.code !== main.code ||
      problem.message !== main.message ||
      problem.file !== main.file ||
      problem.line !== main.line,
  );
}

/** A problem's place, relative to the plugin's folder when it is inside. */
export function problemPlace(problem: DevProblem, folder: string): string | null {
  if (!problem.file) return null;
  const prefix = folder.endsWith('/') || folder.endsWith('\\') ? folder : `${folder}/`;
  const windowsPrefix = folder.endsWith('\\') ? folder : `${folder}\\`;
  const file = problem.file.startsWith(prefix)
    ? problem.file.slice(prefix.length)
    : problem.file.startsWith(windowsPrefix)
      ? problem.file.slice(windowsPrefix.length)
      : problem.file;
  if (problem.line === null) return file;
  return problem.column === null
    ? `${file}:${problem.line}`
    : `${file}:${problem.line}:${problem.column}`;
}
