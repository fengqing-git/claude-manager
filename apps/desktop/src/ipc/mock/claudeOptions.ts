import type { Methods } from '../methods';
import type { ClaudeLaunchOption } from '../types';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

/** The daemon's catalog, in its order. */
export const MOCK_LAUNCH_OPTIONS: readonly ClaudeLaunchOption[] = [
  {
    id: 'chrome',
    flags: ['--chrome'],
    env: [],
    decidedBy: ['--chrome', '--no-chrome'],
    isForPrintMode: true,
    isForApp: true,
    isRisky: false,
    isExperimental: false,
  },
  {
    id: 'skip-permissions',
    flags: ['--dangerously-skip-permissions'],
    env: [],
    decidedBy: [
      '--dangerously-skip-permissions',
      '--permission-mode',
      '--allow-dangerously-skip-permissions',
    ],
    isForPrintMode: true,
    isForApp: true,
    isRisky: true,
    isExperimental: false,
  },
  {
    id: 'code-mode',
    flags: [],
    env: [{ name: 'CLAUDE_CODE_EXPERIMENTAL_CODE_MODE', value: '1' }],
    decidedBy: [],
    isForPrintMode: false,
    isForApp: true,
    isRisky: false,
    isExperimental: true,
  },
  {
    id: 'fullscreen',
    flags: [],
    env: [{ name: 'CLAUDE_CODE_NO_FLICKER', value: '1' }],
    decidedBy: [],
    isForPrintMode: false,
    isForApp: false,
    isRisky: false,
    isExperimental: false,
  },
];

const MAX_OPTIONS = 32;
const ID = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;

/**
 * The set an account asked for, as the daemon keeps it: sorted and without duplicates. Each id
 * must be in the catalog or already be the account's, as one a newer version turned on.
 */
export function chosenOptions(
  runtime: MockRuntime,
  requested: readonly string[],
  current: readonly string[],
): string[] {
  if (requested.length > MAX_OPTIONS) runtime.fail('invalid_request', 'too many launch options');
  const unknown = requested.find(
    (id) => !MOCK_LAUNCH_OPTIONS.some((option) => option.id === id) && !current.includes(id),
  );
  if (unknown !== undefined) {
    const shown = [...unknown].slice(0, 48).join('');
    runtime.fail('invalid_request', `unknown launch option ${JSON.stringify(shown)}`, {
      option: shown,
      known: MOCK_LAUNCH_OPTIONS.map((option) => option.id).join(', '),
    });
  }
  return [...new Set(requested.filter((id) => id.length <= 48 && ID.test(id)))].sort();
}

export function claudeOptionHandlers(runtime: MockRuntime) {
  const launchOptions: Handler<'claude.launchOptions'> = () =>
    structuredClone([...MOCK_LAUNCH_OPTIONS]);
  const extension: Handler<'browser.claudeExtension'> = ({ instance }) => {
    const id = runtime.findInstance(instance).instance.id;
    return { instance: id, isInstalled: runtime.state.claudeExtensions.has(id) };
  };
  return { 'claude.launchOptions': launchOptions, 'browser.claudeExtension': extension };
}
