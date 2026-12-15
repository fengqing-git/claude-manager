import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { detectHost, isMac, isWindows } from '@/lib/platform';
import type { HostBridge, Unsubscribe } from './client';
import { DaemonError, isApiError, toApiError } from './errors';
import {
  type ApiError,
  BOOT_PHASES,
  type BootPhase,
  type DesktopApp,
  type InstanceId,
} from './types';

// The desktop apps of an account's Linux, Claude Desktop and Google Chrome, as the shell
// reports them (docs/claude-desktop.md, 「殼 ↔ 主視窗」).

export const DESKTOP_PHASES = [
  'starting',
  'installing',
  'opening',
  'running',
  'closed',
  'failed',
] as const;

export type DesktopPhase = (typeof DESKTOP_PHASES)[number];

export interface DesktopStatus {
  instance: InstanceId;
  /** `chrome` for Google Chrome; left out for Claude Desktop. */
  app?: Extract<DesktopApp, 'chrome'>;
  phase: DesktopPhase;
  /** While `starting`. */
  bootPhase?: BootPhase;
  /** While `installing`: bytes downloaded so far. */
  received?: number;
  /** While `installing`, once known. */
  total?: number;
  /** When `failed`. */
  error?: ApiError;
}

/** What the window asks of the shell about Claude Desktop. */
export interface DesktopAppBridge {
  /** Whether this computer can show Claude Desktop's windows at all. */
  readonly isSupported: boolean;
  /** Opens the account's app (Claude Desktop unless said), or brings its windows forward. */
  open(instance: InstanceId, app?: DesktopApp): Promise<void>;
  /**
   * Ends the account's app as quitting it from one of its windows does, resolving once it is
   * over (`busy` while it is still closing). Absent where nothing here can end it.
   */
  close?(instance: InstanceId, app?: DesktopApp): Promise<void>;
  /**
   * Has the account's app that another Claude Manager shows quit there, as its own menu would,
   * then opens it here, resolving once it is opening (`busy` with `not_closed` when the other
   * side never let go). Absent where nothing here can take it over.
   */
  takeOver?(instance: InstanceId, app?: DesktopApp): Promise<void>;
  /**
   * The person declined to take the app over: the shell forgets the refusal's status, so a
   * reloaded window doesn't ask again, and for Chrome the page that waited for it. Absent where
   * nothing here keeps them.
   */
  dismiss?(instance: InstanceId, app?: DesktopApp): Promise<void>;
  /** Every app of every account that has a status right now, for a page that just loaded. */
  statuses(): Promise<DesktopStatus[]>;
  onStatus(listener: (status: DesktopStatus) => void): Unsubscribe;
}

/**
 * An open the person asked for, refused because another Claude Manager, on another computer or
 * in another window, shows the account's app: the shell says so in a `failed` status too.
 */
export function isOpenElsewhere(error: unknown): boolean {
  return toApiError(error).params?.reason === 'open_elsewhere';
}

/** `takeOver` gave up: the app shown elsewhere never quit there. */
export function isNotClosed(error: unknown): boolean {
  return toApiError(error).params?.reason === 'not_closed';
}

/** `takeOver` failed for want of a folder shared with the account, to quit the app there from. */
export function isFolderProblem(error: unknown): boolean {
  return toApiError(error).params?.step === 'shared_folder';
}

const STATUS_EVENT = 'desktop-status';
const MAX_INSTANCE_CHARS = 128;
const MAX_STATUSES = 256;

const phases: ReadonlySet<string> = new Set(DESKTOP_PHASES);
const bootPhases: ReadonlySet<string> = new Set(BOOT_PHASES);

function byteCount(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : undefined;
}

/** A status from the shell, checked field by field; anything malformed is dropped. */
export function parseDesktopStatus(value: unknown): DesktopStatus | null {
  if (typeof value !== 'object' || value === null) return null;
  const raw = value as Record<string, unknown>;
  const { instance, phase } = raw;
  if (typeof instance !== 'string' || instance === '' || instance.length > MAX_INSTANCE_CHARS) {
    return null;
  }
  if (typeof phase !== 'string' || !phases.has(phase)) return null;
  // An app this window doesn't know must not pass for Claude Desktop.
  const { app = 'claude' } = raw;
  if (app !== 'claude' && app !== 'chrome') return null;
  const status: DesktopStatus = { instance, phase: phase as DesktopPhase };
  if (app === 'chrome') status.app = app;
  if (typeof raw.bootPhase === 'string' && bootPhases.has(raw.bootPhase)) {
    status.bootPhase = raw.bootPhase as BootPhase;
  }
  const received = byteCount(raw.received);
  const total = byteCount(raw.total);
  if (received !== undefined) status.received = received;
  if (total !== undefined && total > 0) status.total = total;
  if (phase === 'failed') {
    status.error = isApiError(raw.error)
      ? raw.error
      : {
          code: 'internal',
          message: `${app === 'chrome' ? 'Google Chrome' : 'Claude Desktop'} stopped without saying why`,
        };
  }
  return status;
}

async function command<T>(name: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(name, args);
  } catch (error) {
    throw new DaemonError(toApiError(error));
  }
}

/** The command's arguments; Claude Desktop is the app when none is named. */
function appArgs(instance: InstanceId, app: DesktopApp | undefined): Record<string, unknown> {
  return app === 'chrome' ? { instance, app } : { instance };
}

function createTauriDesktopApp(): DesktopAppBridge {
  return {
    isSupported: isMac() || isWindows(),
    open: (instance, app) => command<void>('desktop_open', appArgs(instance, app)),
    close: (instance, app) => command<void>('desktop_close', appArgs(instance, app)),
    takeOver: (instance, app) => command<void>('desktop_take_over', appArgs(instance, app)),
    dismiss: (instance, app) => command<void>('desktop_dismiss', appArgs(instance, app)),
    async statuses() {
      const list = await command<unknown>('desktop_statuses');
      if (!Array.isArray(list)) return [];
      return list
        .slice(0, MAX_STATUSES)
        .map(parseDesktopStatus)
        .filter((status): status is DesktopStatus => status !== null);
    },
    onStatus(listener) {
      let isActive = true;
      const stop = listen<unknown>(STATUS_EVENT, ({ payload }) => {
        const status = parseDesktopStatus(payload);
        if (isActive && status) listener(status);
      });
      return () => {
        isActive = false;
        void stop.then((unlisten) => unlisten()).catch(() => {});
      };
    },
  };
}

const UNSUPPORTED: DesktopAppBridge = {
  isSupported: false,
  open: () =>
    Promise.reject(
      new DaemonError({ code: 'invalid_request', message: 'Claude Desktop is not available here' }),
    ),
  statuses: async () => [],
  onStatus: () => () => {},
};

const provided = new WeakMap<HostBridge, DesktopAppBridge>();
let tauri: DesktopAppBridge | null = null;

/** The mock hands in its own for the host it made; the desktop shell needs none. */
export function provideDesktopApp(host: HostBridge, bridge: DesktopAppBridge): void {
  provided.set(host, bridge);
}

export function desktopAppFor(host: HostBridge): DesktopAppBridge {
  const bridge = provided.get(host);
  if (bridge) return bridge;
  if (detectHost() !== 'tauri') return UNSUPPORTED;
  tauri ??= createTauriDesktopApp();
  return tauri;
}
