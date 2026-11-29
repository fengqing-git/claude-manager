import { isWindows } from '@/lib/platform';
import type { AppLocation, GateService } from '../client';
import { apiError, DaemonError } from '../errors';
import type { ApiError } from '../types';
import { HOME } from './fixtures';
import type { Lifecycle } from './lifecycle';
import type { MockRuntime } from './runtime';

export const MOCK_APPLICATIONS_APP = '/Applications/Claude Manager.app';
export const MOCK_HOME_APPLICATIONS_APP = `${HOME}/Applications/Claude Manager.app`;
export const MOCK_DOWNLOADED_APP = `${HOME}/Downloads/Claude Manager.app`;

const INSTALLED: AppLocation = {
  path: MOCK_APPLICATIONS_APP,
  isTranslocated: false,
  isWritable: true,
  applications: null,
  settle: 'manual',
};

/** Opened straight from the download, so macOS runs a read-only copy of it. */
const DOWNLOADED: AppLocation = {
  path: MOCK_DOWNLOADED_APP,
  isTranslocated: true,
  isWritable: false,
  applications: MOCK_APPLICATIONS_APP,
  settle: 'move',
};

/** `otherVersion` runs accounts it can't count. */
type ServicePreview = GateService['state'] | 'otherVersion';

interface BlockedLaunch {
  location: AppLocation;
  service: ServicePreview;
}

/** What `?launchBlocked=<name>` previews; a bare `?launchBlocked` is `move`. */
const BLOCKED_LAUNCHES: Record<
  string,
  { location?: Partial<AppLocation>; service?: ServicePreview }
> = {
  move: {},
  home: { location: { applications: MOCK_HOME_APPLICATIONS_APP } },
  busy: { service: 'running' },
  other: { service: 'otherVersion' },
  unreachable: { service: 'unreachable' },
  open: { location: { settle: 'open' } },
  reopen: { location: { path: MOCK_APPLICATIONS_APP, applications: null, settle: 'reopen' } },
  manual: { location: { isTranslocated: false, applications: null, settle: 'manual' } },
};

/**
 * Where the shell finds the app on disk, and moving it into the Applications folder, which
 * stops everything and opens the app again from there.
 */
export class MockAppLocation {
  private location: AppLocation = INSTALLED;
  private blocked: BlockedLaunch | null = null;
  private failNextMove = false;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly lifecycle: Lifecycle,
  ) {}

  /** As the shell reports it: nothing on Windows, which has no app bundle. */
  current(): AppLocation | null {
    return isWindows() ? null : structuredClone(this.location);
  }

  /** From now on the launch is one the shell refused to start, as `name` previews it. */
  blockLaunch(name: string): void {
    if (isWindows()) return;
    const preview = BLOCKED_LAUNCHES[name] ?? BLOCKED_LAUNCHES.move ?? {};
    this.blocked = {
      location: { ...DOWNLOADED, ...preview.location },
      service: preview.service ?? 'none',
    };
  }

  launchBlocked(): AppLocation | null {
    return this.blocked ? structuredClone(this.blocked.location) : null;
  }

  /** Asking a background service takes the shell a moment. */
  async launchBlockedService(): Promise<GateService> {
    await this.runtime.sleep(this.runtime.options.live ? 1200 : 0);
    switch (this.blocked?.service) {
      case 'running':
        return { state: 'running', accounts: this.runningAccounts() };
      case 'otherVersion':
        return { state: 'running', accounts: null };
      case 'unreachable':
        return { state: 'unreachable' };
      default:
        return { state: 'none' };
    }
  }

  /** Opened straight from the download, so macOS runs a read-only copy of it. */
  translocate(): void {
    this.location = structuredClone(DOWNLOADED);
  }

  failNext(): void {
    this.failNextMove = true;
  }

  /** Why the shell can't replace the app where it is, checked before anything stops. */
  installRefusal(): ApiError | null {
    const location = this.current();
    if (!location || location.isWritable) return null;
    return apiError(
      'update_location_read_only',
      'the app runs from a location it cannot write to',
      location.applications
        ? { path: location.path, applications: location.applications }
        : { path: location.path },
    );
  }

  async move(): Promise<void> {
    if (this.blocked) return this.settleBlocked(this.blocked);
    const location = this.current();
    if (!location?.applications) {
      throw new DaemonError(apiError('invalid_request', 'the app is already where it belongs'));
    }
    const { live } = this.runtime.options;
    // The shell copies and checks the bundle first; only then does anything stop.
    await this.runtime.sleep(live ? 1600 : 0);
    if (this.failNextMove) {
      this.failNextMove = false;
      throw new DaemonError(
        apiError('app_move_failed', 'moving the app failed', {
          detail: 'Permission denied (os error 13)',
          path: location.path,
        }),
      );
    }
    await Promise.all(
      this.runtime.state.instances.map((entry) => this.lifecycle.stop(entry, true)),
    );
    this.location = INSTALLED;
    this.runtime.setConnection('reconnecting');
    this.runtime.schedule(live ? 1800 : 0, () => this.runtime.setConnection('connected'));
  }

  /** The shell quits the blocked window once the app opens from an Applications folder. */
  private async settleBlocked({ location, service }: BlockedLaunch): Promise<void> {
    if (location.settle === 'manual') {
      throw new DaemonError(apiError('invalid_request', 'the app can’t move itself from here'));
    }
    await this.runtime.sleep(this.runtime.options.live ? 1600 : 0);
    if (service === 'unreachable') {
      throw new DaemonError(
        apiError('app_move_failed', 'the background service does not answer', {
          reason: 'service_unreachable',
          path: location.path,
        }),
      );
    }
    console.warn(
      `Claude Manager would open from ${location.applications ?? location.path} now (mock).`,
    );
  }

  private runningAccounts(): number {
    return this.runtime.state.instances.filter((entry) => entry.status.state.kind === 'running')
      .length;
  }
}
