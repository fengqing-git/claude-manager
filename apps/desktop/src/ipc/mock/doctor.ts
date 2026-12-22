import type { Check } from '../types';
import { disksOf, type MockPlaceHealth } from './disks';
import type { MockRuntime } from './runtime';

const GIB = 1024 ** 3;

function check(
  id: Check['id'],
  status: Check['status'],
  outcome: Check['outcome'],
  params?: Record<string, string>,
  fix: string | null = null,
): Check {
  return params ? { id, status, outcome, params, fix } : { id, status, outcome, fix };
}

/** A place outside the data folder: whether it is there, and how much room its disk has. */
function placeCheck(place: MockPlaceHealth): Check {
  const { path, missing, availableBytes, hasLeftovers } = place;
  const accounts = place.accounts.join(', ');
  if (missing && place.accounts.length === 0 && hasLeftovers) {
    return check('disk_location', 'info', 'leftover', { path });
  }
  if (missing) {
    const isDenied = missing.cause === 'refused' || missing.cause === 'noPermission';
    return check('disk_location', 'error', isDenied ? 'denied' : 'missing', { path, accounts });
  }
  const free = Math.floor(availableBytes / GIB);
  const params = { path, free: String(free), accounts };
  if (free < 10) return check('disk_location', 'error', 'critical', params);
  if (free < 30) return check('disk_location', 'warning', 'low', params);
  return check('disk_location', 'ok', 'ok', params);
}

/** `system.doctor` for the mock: the same checks, built from its state. */
export function doctorChecks(runtime: MockRuntime): Check[] {
  const { shortcuts, components } = runtime.state;
  const shadowed = Object.keys(shortcuts.shadowed);
  const linux = components.find((component) => component.id === 'linux');
  const places = disksOf(runtime).health();

  return [
    check('daemon', 'ok', 'ok', { version: '0.1.0', protocol: '1' }),
    check('data_dir', 'ok', 'ok'),
    check('disk_space', 'ok', 'ok', { free: '312' }),
    ...places.map(placeCheck),
    check('filevault', 'ok', 'ok'),
    ...places
      .filter(({ missing }) => !missing)
      .map(({ path, isEncrypted }) =>
        isEncrypted
          ? check('disk_location_encryption', 'ok', 'ok', { path })
          : check('disk_location_encryption', 'warning', 'off', { path }),
      ),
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
