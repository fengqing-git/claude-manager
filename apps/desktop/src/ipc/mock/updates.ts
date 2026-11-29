import { currentLanguage, serverLanguage } from '@/i18n';
import { apiError, DaemonError } from '../errors';
import type { Methods } from '../methods';
import type { UpdateRelease, UpdateStatus } from '../types';
import type { MockAppLocation } from './appLocation';
import type { Lifecycle } from './lifecycle';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

const DAY = 86_400_000;
/** About 46 MB, as a zipped app bundle. */
const SIZE = 48_213_504;

export type MockUpdateScenario =
  | 'upToDate'
  | 'available'
  | 'downloading'
  | 'ready'
  | 'failed'
  | 'required'
  | 'installFails'
  /** Downloaded, but the app runs straight from the download, so it can't replace itself. */
  | 'readOnlyLocation'
  /** As `readOnlyLocation`, and moving the app into the Applications folder fails too. */
  | 'moveFails'
  /** GitHub could not be reached, so nobody knows whether a newer version exists. */
  | 'checkFailed'
  /** As `checkFailed`, while the account server requires a newer version. */
  | 'requiredCheckFailed';

const NOTES = {
  'zh-TW': [
    '- 新增手機遙控',
    '- 帳號總覽的狀態更新得更快',
    '- 修正代理伺服器測試偶爾逾時的問題',
  ].join('\n'),
  en: [
    '- Phone remote control',
    '- The account overview updates faster',
    '- Fixed proxy tests that sometimes timed out',
  ].join('\n'),
};

/** The next minor version after `version`: 0.1.3 → 0.2.0. */
export function nextVersion(version: string): string {
  const [major = 0, minor = 0] = version.split('.').map(Number);
  return `${major}.${minor + 1}.0`;
}

/**
 * The daemon's update checker and downloader: a newer version on the server, its download with
 * progress, and installing it, which the shell does by replacing and reopening the app.
 */
export class MockUpdates {
  status: UpdateStatus;
  private cancelDownload: (() => void) | null = null;
  private failNextDownload = false;
  private failNextInstall = false;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly lifecycle: Lifecycle,
    private readonly location: MockAppLocation,
  ) {
    this.status = {
      current: __APP_VERSION__,
      required: false,
      state: { kind: 'idle' },
      checkedAt: new Date(runtime.now() - 2 * 3_600_000).toISOString(),
    };
  }

  private release(): UpdateRelease {
    return {
      version: nextVersion(this.status.current),
      notes: NOTES[serverLanguage(currentLanguage())],
      publishedAt: new Date(this.runtime.now() - DAY).toISOString(),
      size: SIZE,
    };
  }

  private set(patch: Partial<UpdateStatus>): UpdateStatus {
    this.status = { ...this.status, ...patch };
    this.runtime.emit({ event: 'update.changed', data: structuredClone(this.status) });
    return structuredClone(this.status);
  }

  private stopDownload(): void {
    this.cancelDownload?.();
    this.cancelDownload = null;
  }

  private check = async (): Promise<UpdateStatus> => {
    const before = this.status.state;
    if (before.kind === 'downloading' || before.kind === 'ready')
      return structuredClone(this.status);
    this.set({ state: { kind: 'checking' } });
    await this.runtime.sleep(this.runtime.options.live ? 900 : 0);
    const latest = this.status.latest;
    return this.set({
      state: latest ? { kind: 'available' } : { kind: 'idle' },
      checkedAt: new Date(this.runtime.now()).toISOString(),
    });
  };

  /** Progress in steps, as the daemon reports it, then verified and ready. */
  private download = (): UpdateStatus => {
    const { latest, state } = this.status;
    if (!latest) return this.runtime.fail('invalid_request', 'there is no newer version');
    if (state.kind === 'downloading' || state.kind === 'ready') return structuredClone(this.status);
    this.stopDownload();
    const steps = this.runtime.options.live ? 28 : 4;
    const every = this.runtime.options.live ? 180 : 10;
    const total = latest.size;
    let step = 0;
    const tick = () => {
      step += 1;
      if (this.failNextDownload && step === Math.ceil(steps / 2)) {
        this.failNextDownload = false;
        this.cancelDownload = null;
        this.set({
          state: {
            kind: 'failed',
            error: apiError('update_invalid', 'the download does not match its signature'),
          },
        });
        return;
      }
      if (step >= steps) {
        this.cancelDownload = null;
        this.set({ state: { kind: 'ready' } });
        return;
      }
      const received = Math.min(total, Math.round((total * step) / steps));
      this.set({ state: { kind: 'downloading', received, total } });
      this.cancelDownload = this.runtime.schedule(every, tick);
    };
    const started = this.set({ state: { kind: 'downloading', received: 0, total } });
    this.cancelDownload = this.runtime.schedule(every, tick);
    return started;
  };

  /** What the shell does: stop everything, replace the app, open the new version. */
  async install(): Promise<void> {
    const { latest, state } = this.status;
    if (!latest || state.kind !== 'ready') {
      throw new DaemonError(apiError('invalid_request', 'no update is ready to install'));
    }
    const refusal = this.location.installRefusal();
    if (refusal) throw new DaemonError(refusal);
    await Promise.all(
      this.runtime.state.instances.map((entry) => this.lifecycle.stop(entry, true)),
    );
    if (this.failNextInstall) {
      this.failNextInstall = false;
      await this.runtime.sleep(this.runtime.options.live ? 1200 : 0);
      const detail =
        serverLanguage(currentLanguage()) === 'en'
          ? 'The new version’s signature didn’t check out; this version stays.'
          : '新版本的簽章檢查沒有通過，已保留目前的版本。';
      throw new DaemonError(apiError('update_failed', 'installing failed', { detail }));
    }
    this.runtime.setConnection('reconnecting');
    this.runtime.schedule(this.runtime.options.live ? 1800 : 0, () => {
      this.status = {
        current: latest.version,
        required: false,
        state: { kind: 'idle' },
        checkedAt: new Date(this.runtime.now()).toISOString(),
      };
      this.runtime.setConnection('connected');
      this.runtime.emit({ event: 'update.changed', data: structuredClone(this.status) });
    });
  }

  handlers(): { [M in keyof Methods]?: Handler<M> } {
    return {
      'update.status': () => structuredClone(this.status),
      'update.check': this.check,
      'update.download': this.download,
    };
  }

  scenario(name: MockUpdateScenario): void {
    this.stopDownload();
    const latest = this.release();
    const base = { checkedAt: new Date(this.runtime.now()).toISOString() };
    switch (name) {
      case 'upToDate':
        this.status = { current: this.status.current, required: false, state: { kind: 'idle' } };
        this.set(base);
        return;
      case 'available':
        this.status = { ...this.status, minimumVersion: undefined, required: false };
        this.set({ ...base, latest, state: { kind: 'available' } });
        return;
      case 'downloading':
        this.status = { ...this.status, latest, state: { kind: 'available' } };
        this.download();
        return;
      case 'ready':
        this.set({ ...base, latest, state: { kind: 'ready' } });
        return;
      case 'failed':
        this.status = { ...this.status, latest, state: { kind: 'available' } };
        this.failNextDownload = true;
        this.download();
        return;
      case 'installFails':
        this.failNextInstall = true;
        this.set({ ...base, latest, state: { kind: 'ready' } });
        return;
      case 'moveFails':
        this.location.translocate();
        this.location.failNext();
        this.set({ ...base, latest, state: { kind: 'ready' } });
        return;
      case 'readOnlyLocation':
        this.location.translocate();
        this.set({ ...base, latest, state: { kind: 'ready' } });
        return;
      case 'required':
        this.set({
          ...base,
          latest,
          required: true,
          minimumVersion: latest.version,
          state: { kind: 'available' },
        });
        return;
      case 'checkFailed':
      case 'requiredCheckFailed': {
        const required = name === 'requiredCheckFailed';
        this.status = {
          current: this.status.current,
          required,
          checkedAt: this.status.checkedAt,
          state: { kind: 'idle' },
        };
        this.set({
          minimumVersion: required ? latest.version : undefined,
          state: {
            kind: 'failed',
            error: apiError('update_failed', 'the update failed: GitHub could not be reached', {
              stage: 'check',
              reason: 'unreachable',
            }),
          },
        });
        return;
      }
    }
  }
}
