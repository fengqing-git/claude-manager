import type { HeldTerminalSession, TerminalHandlers, TerminalSession } from '../client';
import { apiError } from '../errors';
import type { MethodName } from '../methods';
import type {
  AttachChatHost,
  AttachParams,
  ChatHost,
  ChatHostDetachReason,
  ChatHostEndedBy,
  ChatHostRecovery,
  ChatHostRole,
  ChatHostSlot,
  ChatHostState,
  ChatRecord,
  ChatRecoveryCause,
} from '../types';
import { checkRecord, imageType, MAX_CHAT_HOSTS, MockImages } from './chatHostLimits';
import { sharedFolderFor } from './folderHandlers';
import { HeldRole } from './heldRole';
import type { MockRuntime } from './runtime';

type AnyHandler = (params: unknown) => unknown;

interface MockHost {
  id: string;
  instance: string;
  cwd: string;
  record: ChatRecord;
  revision: number;
  appVersion: string;
  roles: Partial<Record<ChatHostRole, HeldRole>>;
  /** Why it ended, when its programs do not say: the service restarted, or it sat idle. */
  endedBy: ChatHostEndedBy | null;
  images: MockImages;
  /** The daemon rebuilding its conversation, or stopped after too many. */
  recovery: ChatHostRecovery | null;
}

/** How long a rebuild takes in the preview, until the new `claude` says hello. */
const REBUILD_MS = 8_000;
/** Rebuilds in a row the daemon allows before it stops (`max_rebuilds`). */
const MAX_REBUILDS = 3;

/** Opens a mock program's session, as `terminal.attach` without a host does. */
export type OpenSession = (params: AttachParams, handlers: TerminalHandlers) => TerminalSession;

/**
 * The mock's chat hosts (`chatHost.*`): each Claude chat tab's two programs, held across the
 * window coming and going, with what they wrote kept for the next window to replay.
 */
export class MockChatHosts {
  private readonly hosts = new Map<string, MockHost>();

  constructor(
    private readonly runtime: MockRuntime,
    private readonly open: OpenSession,
    private readonly appVersion: () => string,
  ) {}

  handlers(): Partial<Record<MethodName, AnyHandler>> {
    const handlers: {
      [M in
        | 'chatHost.list'
        | 'chatHost.create'
        | 'chatHost.update'
        | 'chatHost.end'
        | 'chatHost.putImage'
        | 'chatHost.image'
        | 'chatHost.dropImage']: AnyHandler;
    } = {
      'chatHost.list': (params) => {
        const { instance } = params as { instance?: string };
        const id = instance === undefined ? null : this.runtime.findInstance(instance).instance.id;
        return [...this.hosts.values()]
          .filter((host) => id === null || host.instance === id)
          .map((host) => this.view(host));
      },
      'chatHost.create': (params) => {
        const { instance, cwd, record } = params as {
          instance: string;
          cwd: string;
          record: unknown;
        };
        const entry = this.runtime.findInstance(instance);
        if (!sharedFolderFor(this.runtime, entry.instance.id, cwd)) {
          return this.runtime.fail('folder_not_shared', `${cwd} is not shared with the account`, {
            path: cwd,
            account: `claude${entry.instance.slot}`,
          });
        }
        if (this.hosts.size >= MAX_CHAT_HOSTS) {
          return this.runtime.fail('busy', 'as many chats are held as can be');
        }
        const host: MockHost = {
          id: crypto.randomUUID(),
          instance: entry.instance.id,
          cwd,
          record: this.checked(record),
          revision: 1,
          appVersion: this.appVersion(),
          roles: {},
          endedBy: null,
          images: new MockImages(),
          recovery: null,
        };
        this.hosts.set(host.id, host);
        this.changed(host);
        return this.view(host);
      },
      'chatHost.update': (params) => {
        const {
          host: id,
          record,
          revision,
        } = params as {
          host: string;
          record: unknown;
          revision: number;
        };
        const host = this.find(id);
        if (host.revision !== revision) {
          return this.runtime.fail('conflict', 'the record changed meanwhile', {
            revision: String(host.revision),
          });
        }
        host.record = this.checked(record);
        host.revision += 1;
        this.changed(host);
        return this.view(host);
      },
      'chatHost.end': (params) => {
        const host = this.find((params as { host: string }).host);
        for (const role of Object.values(host.roles)) role?.end();
        this.hosts.delete(host.id);
        this.runtime.emit({ event: 'chatHost.removed', data: { id: host.id } });
        return null;
      },
      'chatHost.putImage': (params) => {
        const { host, data } = params as { host: string; data: string };
        const mediaType = imageType(data);
        if (!mediaType) return this.runtime.fail('invalid_request', 'not a picture');
        const total = [...this.hosts.values()].reduce((sum, other) => sum + other.images.bytes, 0);
        const added = this.find(host).images.put(data, mediaType, total);
        return added ?? this.runtime.fail('invalid_request', 'too many pictures');
      },
      'chatHost.image': (params) => {
        const { host, image } = params as { host: string; image: string };
        const kept = this.find(host).images.get(image);
        return kept ?? this.runtime.fail('not_found', `image ${image} was not found`);
      },
      'chatHost.dropImage': (params) => {
        const { host, image } = params as { host: string; image: string };
        this.find(host).images.drop(image);
        return null;
      },
    };
    return handlers;
  }

  /** `terminal.attach` with `host`: a new program in that role, the caller watching it. */
  startHeld(
    params: AttachParams,
    slot: ChatHostSlot,
    handlers: TerminalHandlers,
  ): HeldTerminalSession {
    const host = this.hosts.get(slot.id);
    if (!host || this.state(host).kind === 'ended') return this.refused(handlers, slot.id);
    // A new program in a role ends the one it had.
    host.roles[slot.role]?.end();
    const role = new HeldRole(
      slot.role,
      params.tty ? { cols: params.tty.cols, rows: params.tty.rows } : null,
      (inner) => this.open(params, inner),
      this.clock(),
      () => this.changed(host),
    );
    host.roles[slot.role] = role;
    return role.openerView(handlers);
  }

  /** `chatHost.attach`: watches a held role again, from its replay. */
  attach(params: AttachChatHost, handlers: TerminalHandlers): HeldTerminalSession {
    const host = this.hosts.get(params.host);
    const role = host?.roles[params.role];
    if (!host || !role || this.state(host).kind === 'ended') {
      return this.refused(handlers, params.host);
    }
    return role.attach(handlers, params.after);
  }

  // ── Controls for development and tests ──

  /** Every window lets go without a word, as when the page reloads: the programs go on. */
  dropViewers(): void {
    for (const host of this.hosts.values()) {
      for (const role of Object.values(host.roles)) role?.drop();
    }
  }

  /** The window's connection broke: each stream it watched with breaks, the programs go on. */
  breakViewers(): void {
    for (const host of this.hosts.values()) {
      for (const role of Object.values(host.roles)) role?.disconnect();
    }
  }

  /** Another window takes every watched chat over: its terminal and its bridge alike. */
  takeOver(): number {
    return this.release('taken_over', ['terminal', 'bridge']);
  }

  /** Every watching terminal fell behind and is let go, to attach again from where it was. */
  lag(): number {
    return this.release('lagged', ['terminal']);
  }

  /**
   * The account was deleted, or all data removed (`instance` null): its hosts end, with their
   * records and pictures, as the background service deletes them.
   */
  removeAccount(instance: string | null): void {
    for (const host of [...this.hosts.values()]) {
      if (instance !== null && host.instance !== instance) continue;
      for (const role of Object.values(host.roles)) role?.end();
      this.hosts.delete(host.id);
      this.runtime.emit({ event: 'chatHost.removed', data: { id: host.id } });
    }
  }

  /** The background service restarted: every program is gone, the records stay. */
  daemonRestarted(): void {
    for (const host of this.hosts.values()) {
      for (const role of Object.values(host.roles)) role?.kill();
      host.roles = {};
      host.endedBy = 'daemon_restarted';
    }
  }

  /** Ends every live host's programs while nobody watches, for `reason`. */
  endAll(reason: 'idle' | 'exited'): void {
    for (const host of this.hosts.values()) {
      if (this.state(host).kind === 'ended') continue;
      for (const role of Object.values(host.roles)) {
        role?.drop();
        role?.end();
      }
      if (reason === 'idle') host.endedBy = 'idle';
      this.changed(host);
    }
  }

  /**
   * The daemon rebuilds every live host's conversation after what ran it broke, as the host
   * says until the new `claude` says hello; each rebuild in a row counts.
   */
  rebuild(cause: ChatRecoveryCause = 'claudeEnded'): void {
    for (const host of this.hosts.values()) {
      if (this.state(host).kind === 'ended') continue;
      const attempt = Math.min((host.recovery?.attempt ?? 0) + 1, MAX_REBUILDS);
      const recovery: ChatHostRecovery = {
        state: 'rebuilding',
        cause,
        attempt,
        at: this.runtime.timestamp(),
      };
      host.recovery = recovery;
      this.changed(host);
      this.runtime.schedule(this.runtime.options.live ? REBUILD_MS : 0, () => {
        if (host.recovery !== recovery) return;
        host.recovery = null;
        this.changed(host);
      });
    }
  }

  /**
   * It broke too often in a short while: the daemon stops rebuilding, ends the programs, and
   * the host ends with them until the person continues.
   */
  stopRebuilding(cause: ChatRecoveryCause = 'claudeEnded'): void {
    for (const host of this.hosts.values()) {
      if (this.state(host).kind === 'ended') continue;
      host.recovery = {
        state: 'stopped',
        cause,
        attempt: MAX_REBUILDS,
        at: this.runtime.timestamp(),
      };
      this.changed(host);
      // `claude` first, as the daemon stops what is left under the engine's end.
      host.roles.terminal?.stop();
      host.roles.bridge?.stop();
    }
  }

  /** The hosts were opened by another version of the app. */
  fromOtherVersion(version = '0.0.1'): void {
    for (const host of this.hosts.values()) {
      host.appVersion = version;
      this.changed(host);
    }
  }

  /** The hosts as `chatHost.list` has them. */
  list(): ChatHost[] {
    return [...this.hosts.values()].map((host) => this.view(host));
  }

  /** Lets the window watching `roles` go; counts the hosts whose terminal it let go. */
  private release(reason: ChatHostDetachReason, roles: readonly ChatHostRole[]): number {
    let count = 0;
    for (const host of this.hosts.values()) {
      for (const role of roles) {
        if (host.roles[role]?.release(reason) && role === 'terminal') count += 1;
      }
    }
    return count;
  }

  private clock() {
    return {
      later: (milliseconds: number, task: () => void) => {
        this.runtime.schedule(milliseconds, task);
      },
      latency: () => Math.max(40, this.runtime.options.latency),
    };
  }

  private refused(handlers: TerminalHandlers, id: string): HeldTerminalSession {
    let isClosed = false;
    this.runtime.schedule(0, () => {
      if (!isClosed) {
        handlers.onEvent({ error: apiError('not_found', `chat host ${id} is not there`) });
      }
    });
    const leave = () => {
      isClosed = true;
    };
    return {
      write: () => {},
      pasteImage: () => Promise.reject(apiError('not_found', 'no session')),
      captureClipboardImage: () => Promise.resolve(null),
      resize: () => {},
      ack: () => {},
      close: leave,
      detach: leave,
    };
  }

  private find(id: string): MockHost {
    return (
      this.hosts.get(id) ??
      this.runtime.fail('not_found', `chat host ${id} was not found`, { reference: id })
    );
  }

  private checked(record: unknown): ChatRecord {
    const problem = checkRecord(record);
    if (problem) this.runtime.fail('invalid_request', problem);
    return structuredClone(record as ChatRecord);
  }

  private state(host: MockHost): ChatHostState {
    if (host.endedBy) return { kind: 'ended', endedBy: host.endedBy };
    const roles = Object.values(host.roles).filter((role) => role !== undefined);
    if (roles.length === 0 || roles.some((role) => role.isRunning())) return { kind: 'live' };
    const endedBy = roles.some((role) => role.wentWithAccount()) ? 'instance_stopping' : 'exited';
    return { kind: 'ended', endedBy };
  }

  private view(host: MockHost): ChatHost {
    return structuredClone({
      id: host.id,
      instance: host.instance,
      cwd: host.cwd,
      record: host.record,
      revision: host.revision,
      appVersion: host.appVersion,
      state: this.state(host),
      terminal: host.roles.terminal?.status() ?? null,
      bridge: host.roles.bridge?.status() ?? null,
      engine: 'app',
      chat: null,
      ...(host.recovery ? { recovery: host.recovery } : {}),
    });
  }

  private changed(host: MockHost): void {
    if (this.hosts.get(host.id) !== host) return;
    this.runtime.emit({ event: 'chatHost.changed', data: this.view(host) });
  }
}
