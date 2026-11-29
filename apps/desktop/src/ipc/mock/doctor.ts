import type { Check } from '../types';
import type { MockRuntime } from './runtime';

/** `system.doctor` for the mock: the same checks, built from its state. */
export function doctorChecks(runtime: MockRuntime): Check[] {
  const { shortcuts, components } = runtime.state;
  const shadowed = Object.keys(shortcuts.shadowed);
  const linux = components.find((component) => component.id === 'linux');
  const check = (
    id: Check['id'],
    status: Check['status'],
    outcome: Check['outcome'],
    params?: Record<string, string>,
    fix: string | null = null,
  ): Check => (params ? { id, status, outcome, params, fix } : { id, status, outcome, fix });

  return [
    check('daemon', 'ok', 'ok', { version: '0.1.0', protocol: '1' }),
    check('data_dir', 'ok', 'ok'),
    check('disk_space', 'ok', 'ok', { free: '312' }),
    check('filevault', 'ok', 'ok'),
    check('virtualization', 'ok', 'ok'),
    check('vm_helper', 'ok', 'ok'),
    !shortcuts.installed
      ? check('shortcuts', 'warning', 'not_installed', undefined, 'cm shortcuts install')
      : shadowed.length > 0
        ? check('shortcuts', 'warning', 'shadowed', { commands: shadowed.join(', ') })
        : check('shortcuts', 'ok', 'ok', { dir: shortcuts.dir.replace('/Users/me', '~') }),
    shortcuts.dirOnPath
      ? check('shortcuts_path', 'ok', 'ok', { dir: shortcuts.dir.replace('/Users/me', '~') })
      : check(
          'shortcuts_path',
          'warning',
          'not_on_path',
          { dir: shortcuts.dir.replace('/Users/me', '~') },
          'cm shortcuts install --add-to-path',
        ),
    check('keychain', 'ok', 'ok'),
    linux?.state.kind === 'installed'
      ? check('linux_image', 'ok', 'ok', { version: '20261001-1' })
      : check('linux_image', 'info', 'missing'),
  ];
}
