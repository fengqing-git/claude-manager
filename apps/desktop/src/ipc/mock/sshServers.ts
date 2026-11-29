import { normalizeHost } from '@/lib/validation';
import type { TerminalHandlers, TerminalSession } from '../client';
import { apiError, toApiError } from '../errors';
import type { Methods } from '../methods';
import type {
  ApiError,
  InstanceId,
  OpenSshTerminal,
  SshAuth,
  SshAuthInput,
  SshConfigHost,
  SshForward,
  SshImportResult,
  SshPresentedHostKey,
  SshRoute,
  SshServer,
  SshServerActivity,
  SshTestResult,
  StreamEvent,
} from '../types';
import { ids } from './fixtures';
import type { MockRuntime } from './runtime';
import { createShellProgram } from './scripts/shell';

type Method =
  | 'sshServer.list'
  | 'sshServer.add'
  | 'sshServer.update'
  | 'sshServer.remove'
  | 'sshServer.setAccess'
  | 'sshServer.test'
  | 'sshServer.installKey'
  | 'sshServer.scanConfig'
  | 'sshServer.import'
  | 'sshServer.activity'
  | 'sshServer.closeForward';

type Handlers = {
  [M in Method]: (
    params: Methods[M]['params'],
  ) => Methods[M]['result'] | Promise<Methods[M]['result']>;
};

const NAME = /^[A-Za-z0-9._-]{1,64}$/;
const MINUTE = 60_000;
const NEWLINE = '\r\n';

/** A number from a string, so the same host always shows the same fake key. */
function hash(text: string): number {
  let value = 2166136261;
  for (const character of text) {
    value ^= character.charCodeAt(0);
    value = Math.imul(value, 16777619);
  }
  return value >>> 0;
}

const BASE64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';

function fakeBase64(seed: string, length: number): string {
  let state = hash(seed) || 1;
  let text = '';
  for (let index = 0; index < length; index += 1) {
    state ^= state << 13;
    state ^= state >>> 17;
    state ^= state << 5;
    text += BASE64[(state >>> 0) % 64];
  }
  return text;
}

interface FakeKey {
  algorithm: string;
  fingerprint: string;
  line: string;
}

function hostKeyFor(seed: string, algorithm = 'ssh-ed25519'): FakeKey {
  const prefix =
    algorithm === 'ssh-ed25519' ? 'AAAAC3NzaC1lZDI1NTE5AAAAI' : 'AAAAE2VjZHNhLXNoYTItbmlzdHAyNTY';
  return {
    algorithm,
    fingerprint: `SHA256:${fakeBase64(`fp:${seed}`, 43)}`,
    line: `${algorithm} ${prefix}${fakeBase64(`key:${seed}`, 43)}`,
  };
}

function keyInfo(
  seed: string,
  algorithm: string,
  origin: 'imported' | 'generated',
  hasPassphrase = false,
): SshAuth {
  const key = hostKeyFor(`client:${seed}`, algorithm);
  return {
    kind: 'key',
    algorithm,
    fingerprint: key.fingerprint,
    publicKey: `${key.line} claude-manager@${seed}`,
    origin,
    hasPassphrase,
  };
}

/** What the mock knows beyond the protocol view: the key lines and how the server behaves. */
interface MockSshServer {
  server: SshServer;
  /** The OpenSSH line the user trusted, if any. */
  trusted: string | null;
  /** What the machine shows now; differs from `trusted` after a rebuild. */
  presents: FakeKey;
  version: string;
  system: string;
  latencyMs: number;
  /** Generated keys signing in once the public key was installed. */
  keyInstalled: boolean;
}

interface Activity {
  connections: number;
  jobs: number;
  transfers: number;
  terminals: number;
  forwards: SshForward[];
  lastUsedAt: string | null;
}

const UBUNTU = 'SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13.5';
const DEBIAN = 'SSH-2.0-OpenSSH_9.2p1 Debian-2+deb12u3';

function iso(offset: number): string {
  return new Date(Date.now() + offset).toISOString();
}

function initialServers(): MockSshServer[] {
  const make = (
    id: string,
    fields: Omit<SshServer, 'id' | 'createdAt' | 'updatedAt' | 'hostKey'>,
    behavior: {
      trusted: boolean;
      rebuilt?: boolean;
      version?: string;
      system: string;
      latencyMs: number;
      algorithm?: string;
    },
  ): MockSshServer => {
    const original = hostKeyFor(`${fields.host}:${fields.port}`, behavior.algorithm);
    const presents = behavior.rebuilt
      ? hostKeyFor(`${fields.host}:${fields.port}:rebuilt`, behavior.algorithm)
      : original;
    return {
      server: {
        ...fields,
        id,
        hostKey: behavior.trusted
          ? { algorithm: original.algorithm, fingerprint: original.fingerprint }
          : null,
        createdAt: iso(-12 * 24 * 60 * MINUTE),
        updatedAt: iso(-2 * 24 * 60 * MINUTE),
      },
      trusted: behavior.trusted ? original.line : null,
      presents,
      version: behavior.version ?? UBUNTU,
      system: behavior.system,
      latencyMs: behavior.latencyMs,
      keyInstalled: true,
    };
  };
  return [
    make(
      sshIds.bastion,
      {
        name: 'bastion',
        host: 'bastion.example.net',
        port: 22,
        user: 'ops',
        auth: keyInfo('bastion', 'ssh-ed25519', 'generated'),
        route: { kind: 'direct' },
        note: '跳板機，只用來進入內網，不放任何服務',
        accounts: [ids.work, ids.clientA],
      },
      { trusted: true, system: 'Linux 6.8.0-45-generic x86_64', latencyMs: 31 },
    ),
    make(
      sshIds.ciRunner,
      {
        name: 'ci-runner',
        host: 'ci.internal.example.org',
        port: 22,
        user: 'runner',
        auth: keyInfo('ci-runner', 'ecdsa-sha2-nistp256', 'imported'),
        route: { kind: 'direct' },
        note: 'GitHub Actions 自架 runner，可以重新跑建置與看記錄',
        accounts: [ids.work, ids.personal, ids.clientA, ids.research],
      },
      { trusted: true, system: 'Linux 6.8.0-45-generic x86_64', latencyMs: 44 },
    ),
    make(
      sshIds.homeNas,
      {
        name: 'home-nas',
        host: '192.168.1.10',
        port: 22,
        user: 'admin',
        auth: { kind: 'password' },
        route: { kind: 'direct' },
        note: '家裡的 NAS，備份與照片',
        accounts: [ids.personal],
      },
      {
        trusted: true,
        rebuilt: true,
        version: DEBIAN,
        system: 'Linux 6.1.0-26-amd64 x86_64',
        latencyMs: 6,
      },
    ),
    make(
      sshIds.prodDb,
      {
        name: 'prod-db',
        host: '10.0.1.20',
        port: 22,
        user: 'postgres',
        auth: keyInfo('prod-db', 'ssh-rsa', 'imported', true),
        route: { kind: 'jump', via: sshIds.bastion },
        note: 'PostgreSQL 16 主資料庫。只做唯讀查詢，不要重新啟動服務。',
        accounts: [ids.work],
      },
      { trusted: true, system: 'Linux 6.8.0-45-generic x86_64', latencyMs: 58 },
    ),
    make(
      sshIds.prodWeb,
      {
        name: 'prod-web',
        host: '10.0.1.12',
        port: 22,
        user: 'deploy',
        auth: keyInfo('prod-web', 'ssh-ed25519', 'imported'),
        route: { kind: 'jump', via: sshIds.bastion },
        note: '正式環境網站（Nginx + Node 22），部署用 ~/deploy.sh',
        accounts: [ids.work, ids.clientA],
      },
      { trusted: true, system: 'Linux 6.8.0-45-generic x86_64', latencyMs: 54 },
    ),
    make(
      sshIds.staging,
      {
        name: 'staging',
        host: 'staging.example.com',
        port: 2222,
        user: 'ubuntu',
        auth: { kind: 'password' },
        route: { kind: 'direct' },
        note: '',
        accounts: [ids.work, ids.personal],
      },
      { trusted: true, system: 'Linux 6.8.0-45-generic x86_64', latencyMs: 38 },
    ),
    make(
      sshIds.tokyoGpu,
      {
        name: 'tokyo-gpu',
        host: '203.0.113.50',
        port: 22,
        user: 'zoe',
        auth: keyInfo('tokyo-gpu', 'ssh-ed25519', 'generated'),
        route: { kind: 'proxy', proxy: ids.tokyo },
        note: '訓練用 GPU 機器（4 × L40S），工作放在 /data/runs',
        accounts: [ids.research],
      },
      {
        trusted: false,
        version: DEBIAN,
        system: 'Linux 6.1.0-26-amd64 x86_64',
        latencyMs: 92,
      },
    ),
  ];
}

export const sshIds = {
  bastion: '0192f7a0-0005-7000-8000-000000000001',
  ciRunner: '0192f7a0-0005-7000-8000-000000000002',
  homeNas: '0192f7a0-0005-7000-8000-000000000003',
  prodDb: '0192f7a0-0005-7000-8000-000000000004',
  prodWeb: '0192f7a0-0005-7000-8000-000000000005',
  staging: '0192f7a0-0005-7000-8000-000000000006',
  tokyoGpu: '0192f7a0-0005-7000-8000-000000000007',
} as const;

function initialActivity(): Map<string, Activity> {
  return new Map<string, Activity>([
    [
      sshIds.bastion,
      {
        connections: 1,
        jobs: 0,
        transfers: 0,
        terminals: 0,
        forwards: [],
        lastUsedAt: iso(-MINUTE),
      },
    ],
    [
      sshIds.prodWeb,
      {
        connections: 2,
        jobs: 2,
        transfers: 1,
        terminals: 0,
        forwards: [],
        lastUsedAt: iso(-20_000),
      },
    ],
    [
      sshIds.prodDb,
      {
        connections: 1,
        jobs: 0,
        transfers: 0,
        terminals: 0,
        forwards: [
          {
            id: 'fwd-5432',
            server: sshIds.prodDb,
            instance: ids.work,
            guestPort: 5432,
            target: '127.0.0.1:5432',
            connections: 1,
            openedAt: iso(-14 * MINUTE),
          },
        ],
        lastUsedAt: iso(-2 * MINUTE),
      },
    ],
    [
      sshIds.ciRunner,
      {
        connections: 1,
        jobs: 1,
        transfers: 0,
        terminals: 0,
        forwards: [],
        lastUsedAt: iso(-5_000),
      },
    ],
  ]);
}

/** `~/.ssh/config` as the mock reads it: every key state once, a jump, one already registered. */
function configHosts(): Omit<SshConfigHost, 'existing'>[] {
  const known = (host: string, port: number) => {
    const key = hostKeyFor(`${host}:${port}`);
    return { algorithm: key.algorithm, fingerprint: key.fingerprint };
  };
  return [
    {
      alias: 'devbox',
      host: 'devbox.lan',
      port: 22,
      user: 'zoe',
      identityFile: '~/.ssh/id_ed25519',
      key: 'ready',
      jump: null,
      knownHostKey: known('devbox.lan', 22),
    },
    {
      alias: 'build-server',
      host: '198.51.100.30',
      port: 2200,
      user: 'ci',
      identityFile: '~/.ssh/build_rsa',
      key: 'needsPassphrase',
      jump: null,
      knownHostKey: null,
    },
    {
      alias: 'raspberry',
      host: 'raspberrypi.local',
      port: 22,
      user: 'pi',
      identityFile: null,
      key: 'none',
      jump: null,
      knownHostKey: known('raspberrypi.local', 22),
    },
    {
      alias: 'jump-east',
      host: 'jump-east.example.net',
      port: 22,
      user: 'ops',
      identityFile: '~/.ssh/id_ed25519',
      key: 'ready',
      jump: null,
      knownHostKey: known('jump-east.example.net', 22),
    },
    {
      alias: 'east-app',
      host: '10.8.0.4',
      port: 22,
      user: 'app',
      identityFile: '~/.ssh/id_ed25519',
      key: 'ready',
      jump: 'jump-east',
      knownHostKey: null,
    },
    {
      alias: 'old-vps',
      host: 'vps.example.org',
      port: 22,
      user: 'root',
      identityFile: '~/.ssh/id_dsa',
      key: 'unsupported',
      jump: null,
      knownHostKey: known('vps.example.org', 22),
    },
    {
      alias: 'client-box',
      host: 'box.client.example',
      port: 22,
      user: 'zoe',
      identityFile: '~/.ssh/client_key',
      key: 'unreadable',
      jump: null,
      knownHostKey: null,
    },
    {
      alias: 'staging',
      host: 'staging.example.com',
      port: 2222,
      user: 'ubuntu',
      identityFile: null,
      key: 'none',
      jump: null,
      knownHostKey: known('staging.example.com', 2222),
    },
  ];
}

function looksEncrypted(text: string): boolean {
  return /ENCRYPTED|aes256-ctr|bcrypt/.test(text);
}

function softwareOf(version: string): string {
  return version.includes('Debian') ? 'debian' : 'ubuntu';
}

/**
 * The SSH servers the mock daemon keeps: every route and auth kind, a server never trusted and
 * one whose key changed, activity with jobs, transfers and a forward, and a `~/.ssh/config`
 * with each key state.
 */
export class MockSshServers {
  private servers = initialServers();
  private readonly activity = initialActivity();
  private readonly runtime: MockRuntime;

  constructor(runtime: MockRuntime) {
    this.runtime = runtime;
  }

  /** Background life: the transfer finishes, a job ends, the CI runner keeps working. */
  start(): void {
    this.runtime.schedule(26_000, () => {
      const web = this.activity.get(sshIds.prodWeb);
      if (web) Object.assign(web, { transfers: 0, lastUsedAt: this.runtime.timestamp() });
    });
    this.runtime.schedule(41_000, () => {
      const web = this.activity.get(sshIds.prodWeb);
      if (web) Object.assign(web, { jobs: 1, lastUsedAt: this.runtime.timestamp() });
    });
  }

  private find(id: string): MockSshServer {
    const entry = this.servers.find((candidate) => candidate.server.id === id);
    if (!entry) this.runtime.fail('not_found', `no SSH server ${id}`);
    return entry;
  }

  private list(): SshServer[] {
    return structuredClone(
      [...this.servers]
        .sort((a, b) =>
          a.server.name.localeCompare(b.server.name, undefined, {
            sensitivity: 'base',
            numeric: true,
          }),
        )
        .map((entry) => entry.server),
    );
  }

  private changed(): void {
    this.runtime.emit({ event: 'sshServer.changed', data: this.list() });
  }

  private ordered(accounts: readonly InstanceId[]): InstanceId[] {
    const wanted = new Set(accounts);
    for (const id of wanted) this.runtime.findInstance(id);
    return this.runtime
      .sortedInstances()
      .map((entry) => entry.instance.id)
      .filter((id) => wanted.has(id));
  }

  private checkFields(
    fields: { name: string; host: string; port: number; user: string; note: string },
    self: string | null,
  ): void {
    if (!NAME.test(fields.name)) {
      this.runtime.fail('invalid_name', 'names are 1–64 of A-Z a-z 0-9 . _ -', {
        name: fields.name,
      });
    }
    const taken = this.servers.some(
      (entry) =>
        entry.server.id !== self && entry.server.name.toLowerCase() === fields.name.toLowerCase(),
    );
    if (taken) this.runtime.fail('name_taken', `${fields.name} is taken`, { name: fields.name });
    if (!normalizeHost(fields.host)) {
      this.runtime.fail('invalid_host', `${fields.host} is not a host`, { host: fields.host });
    }
    if (!Number.isInteger(fields.port) || fields.port < 1 || fields.port > 65535) {
      this.runtime.fail('invalid_port', `${fields.port} is not a port`, {
        port: String(fields.port),
      });
    }
    if (!fields.user || fields.user.length > 64 || /[\s\p{Cc}]/u.test(fields.user)) {
      this.runtime.fail('invalid_request', 'the user name is not valid');
    }
    if ([...fields.note].length > 500) this.runtime.fail('invalid_request', 'the note is too long');
  }

  private checkRoute(route: SshRoute, self: string | null): void {
    if (route.kind === 'proxy') {
      this.runtime.findProxy(route.proxy);
      return;
    }
    if (route.kind !== 'jump') return;
    let via: string | null = route.via;
    for (let depth = 0; via; depth += 1) {
      if (via === self || depth >= 4) {
        this.runtime.fail('invalid_request', 'the jump servers would go round in a loop');
      }
      const hop: SshRoute = this.find(via).server.route;
      via = hop.kind === 'jump' ? hop.via : null;
    }
  }

  /** The key a draft or saved server's auth input becomes, or the failure it is. */
  private authFrom(input: SshAuthInput, name: string, previous: SshAuth | null): SshAuth {
    switch (input.kind) {
      case 'password':
        if (!input.password) this.runtime.fail('invalid_request', 'the password is empty');
        return { kind: 'password' };
      case 'key': {
        const text = input.privateKey;
        if (!/PRIVATE KEY-----/.test(text)) {
          this.runtime.fail('ssh_key_invalid', 'not a private key', {
            detail: 'This is not an OpenSSH, PEM or PKCS#8 private key.',
          });
        }
        if (looksEncrypted(text) && input.passphrase !== 'secret') {
          this.runtime.fail('ssh_key_passphrase_required', 'the key needs its passphrase');
        }
        const algorithm = /RSA/.test(text)
          ? 'ssh-rsa'
          : /EC PRIVATE/.test(text)
            ? 'ecdsa-sha2-nistp256'
            : 'ssh-ed25519';
        return keyInfo(`${name}:${text.length}`, algorithm, 'imported', looksEncrypted(text));
      }
      case 'keyFile': {
        if (/missing|nothing/.test(input.path)) {
          this.runtime.fail('ssh_key_invalid', `${input.path} is missing`, {
            detail: 'The file could not be read.',
          });
        }
        const encrypted = /encrypted|work/.test(input.path);
        if (encrypted && input.passphrase !== 'secret') {
          this.runtime.fail('ssh_key_passphrase_required', 'the key needs its passphrase');
        }
        const algorithm = /rsa/.test(input.path) ? 'ssh-rsa' : 'ssh-ed25519';
        return keyInfo(`${name}:${input.path}`, algorithm, 'imported', encrypted);
      }
      case 'generate':
        return keyInfo(`${name}:${Date.now()}`, 'ssh-ed25519', 'generated');
      case 'keep':
        if (!previous) this.runtime.fail('invalid_request', 'nothing to keep');
        return previous;
    }
  }

  /** Every hop before the server must be trusted, as the daemon checks them in order. */
  private jumpProblem(route: SshRoute): ApiError | null {
    let via = route.kind === 'jump' ? route.via : null;
    while (via) {
      const hop = this.find(via);
      if (hop.trusted !== hop.presents.line) {
        return apiError(
          hop.trusted ? 'ssh_host_key_changed' : 'ssh_host_key_unknown',
          `${hop.server.name} is not trusted`,
          {
            fingerprint: hop.presents.fingerprint,
            expected: hop.server.hostKey?.fingerprint ?? '',
          },
        );
      }
      via = hop.server.route.kind === 'jump' ? hop.server.route.via : null;
    }
    return null;
  }

  private latency(entry: { latencyMs: number }, route: SshRoute): number {
    const extra = route.kind === 'jump' ? 18 : route.kind === 'proxy' ? 40 : 0;
    return Math.round(entry.latencyMs + extra + Math.random() * 9);
  }

  private test(params: Methods['sshServer.test']['params']): SshTestResult {
    const saved = params.server ? this.find(params.server) : null;
    const draft = params.draft;
    if (!saved && !draft) this.runtime.fail('invalid_request', 'a server or a draft');
    const base = draft?.base ? this.find(draft.base) : saved;
    const host = draft?.host ?? saved?.server.host ?? '';
    const port = draft?.port ?? saved?.server.port ?? 22;
    const user = draft?.user ?? saved?.server.user ?? '';
    const route = draft?.route ?? saved?.server.route ?? { kind: 'direct' };
    const failed = (
      error: ApiError,
      hostKey: SshPresentedHostKey | null = null,
    ): SshTestResult => ({
      isOk: false,
      hostKey,
      latencyMs: null,
      serverVersion: null,
      system: null,
      error,
    });
    if (!normalizeHost(host)) {
      return failed(apiError('invalid_host', `${host} is not a host`, { host }));
    }
    if (/unreachable|\.invalid$/.test(host)) {
      return failed(
        apiError('ssh_connect_failed', `${host}:${port}: connection refused`, {
          host,
          detail: '連線被拒絕：那個連接埠沒有 SSH 服務在聽。',
        }),
      );
    }
    if (route.kind === 'jump' && route.via === base?.server.id) {
      return failed(apiError('invalid_request', 'a server cannot jump through itself'));
    }
    const jump = this.jumpProblem(route);
    if (jump) return failed(jump);

    const sameAddress = base && base.server.host === host && base.server.port === port;
    const known = this.servers.find(
      (entry) => entry.server.host === host && entry.server.port === port,
    );
    const presents = sameAddress
      ? base.presents
      : (known?.presents ?? hostKeyFor(`${host}:${port}`));
    const trusted = sameAddress ? base.trusted : null;
    const status = trusted === null ? 'new' : trusted === presents.line ? 'trusted' : 'changed';
    const shown: SshPresentedHostKey = {
      algorithm: presents.algorithm,
      fingerprint: presents.fingerprint,
      key: presents.line,
      status,
    };
    const accepted = status === 'trusted' || params.acceptHostKey === presents.line;
    if (!accepted) {
      return failed(
        status === 'new'
          ? apiError('ssh_host_key_unknown', 'the host key is not trusted yet', {
              fingerprint: presents.fingerprint,
            })
          : apiError('ssh_host_key_changed', 'the host key changed', {
              fingerprint: presents.fingerprint,
              expected: base?.server.hostKey?.fingerprint ?? '',
            }),
        shown,
      );
    }
    const authFailed = () =>
      failed(apiError('ssh_auth_failed', `${user} may not sign in`, { user }), shown);
    const auth = draft?.auth ?? { kind: 'keep' };
    try {
      if (auth.kind === 'password' && auth.password === 'wrong') return authFailed();
      if (auth.kind === 'generate' && (!auth.installPassword || auth.installPassword === 'wrong')) {
        return authFailed();
      }
      if (auth.kind !== 'generate' && auth.kind !== 'password') {
        this.authFrom(auth, 'draft', base?.server.auth ?? null);
      }
      if (auth.kind === 'keep' && base && !base.keyInstalled) return authFailed();
    } catch (error) {
      return failed(toApiError(error), shown);
    }
    if (saved && status !== 'trusted') {
      saved.trusted = presents.line;
      saved.server.hostKey = { algorithm: presents.algorithm, fingerprint: presents.fingerprint };
      saved.server.updatedAt = this.runtime.timestamp();
      this.changed();
    }
    const behavior = known ?? base;
    const version = behavior?.version ?? (hash(host) % 2 ? UBUNTU : DEBIAN);
    return {
      isOk: true,
      hostKey: shown,
      latencyMs: this.latency(behavior ?? { latencyMs: 30 + (hash(host) % 50) }, route),
      serverVersion: version,
      system:
        behavior?.system ??
        (softwareOf(version) === 'debian'
          ? 'Linux 6.1.0-26-amd64 x86_64'
          : 'Linux 6.8.0-45-generic x86_64'),
      error: null,
    };
  }

  private add(params: Methods['sshServer.add']['params']): SshServer {
    const fields = { ...params, note: params.note ?? '' };
    this.checkFields(fields, null);
    this.checkRoute(params.route, null);
    const auth = this.authFrom(params.auth, params.name, null);
    const presents = hostKeyFor(`${params.host}:${params.port}`);
    const trusted =
      params.hostKey ??
      this.servers.find(
        (entry) => entry.server.host === params.host && entry.server.port === params.port,
      )?.trusted ??
      null;
    if (params.auth.kind === 'generate' && params.auth.installPassword) {
      if (trusted !== presents.line) {
        this.runtime.fail('ssh_host_key_unknown', 'the host key is not trusted yet', {
          fingerprint: presents.fingerprint,
        });
      }
      if (params.auth.installPassword === 'wrong') {
        this.runtime.fail('ssh_auth_failed', `${params.user} may not sign in`, {
          user: params.user,
        });
      }
    }
    const now = this.runtime.timestamp();
    const entry: MockSshServer = {
      server: {
        id: crypto.randomUUID(),
        name: params.name,
        host: params.host,
        port: params.port,
        user: params.user,
        auth,
        route: params.route,
        hostKey: trusted
          ? { algorithm: presents.algorithm, fingerprint: presents.fingerprint }
          : null,
        note: fields.note,
        accounts: this.ordered(params.accounts ?? []),
        createdAt: now,
        updatedAt: now,
      },
      trusted,
      presents,
      version: hash(params.host) % 2 ? UBUNTU : DEBIAN,
      system: 'Linux 6.8.0-45-generic x86_64',
      latencyMs: 24 + (hash(params.host) % 60),
      keyInstalled: params.auth.kind !== 'generate' || Boolean(params.auth.installPassword),
    };
    this.servers.push(entry);
    this.changed();
    return structuredClone(entry.server);
  }

  private update(params: Methods['sshServer.update']['params']): SshServer {
    const entry = this.find(params.server);
    this.checkFields(params, entry.server.id);
    this.checkRoute(params.route, entry.server.id);
    const auth = this.authFrom(params.auth, params.name, entry.server.auth);
    const moved = entry.server.host !== params.host || entry.server.port !== params.port;
    if (moved) entry.presents = hostKeyFor(`${params.host}:${params.port}`);
    if (params.hostKey) entry.trusted = params.hostKey;
    else if (moved) entry.trusted = null;
    if (params.auth.kind === 'generate') entry.keyInstalled = Boolean(params.auth.installPassword);
    else if (params.auth.kind !== 'keep') entry.keyInstalled = true;
    entry.server = {
      ...entry.server,
      name: params.name,
      host: params.host,
      port: params.port,
      user: params.user,
      auth,
      route: params.route,
      note: params.note,
      hostKey: entry.trusted
        ? { algorithm: entry.presents.algorithm, fingerprint: entry.presents.fingerprint }
        : null,
      updatedAt: this.runtime.timestamp(),
    };
    this.changed();
    return structuredClone(entry.server);
  }

  private remove(id: string): null {
    const entry = this.find(id);
    const jumper = this.servers.find(
      (other) => other.server.route.kind === 'jump' && other.server.route.via === id,
    );
    if (jumper) {
      this.runtime.fail('ssh_server_in_use', `${jumper.server.name} jumps through it`, {
        name: jumper.server.name,
      });
    }
    this.servers = this.servers.filter((other) => other !== entry);
    this.activity.delete(id);
    this.changed();
    return null;
  }

  private installKey(params: Methods['sshServer.installKey']['params']): SshServer {
    const entry = this.find(params.server);
    if (entry.server.auth.kind !== 'key') {
      this.runtime.fail('invalid_request', 'only a server with a key has one to install');
    }
    if (entry.trusted !== entry.presents.line) {
      this.runtime.fail('ssh_host_key_unknown', 'the host key is not trusted yet', {
        fingerprint: entry.presents.fingerprint,
      });
    }
    if (params.password === 'wrong') {
      this.runtime.fail('ssh_auth_failed', `${entry.server.user} may not sign in`, {
        user: entry.server.user,
      });
    }
    entry.keyInstalled = true;
    return structuredClone(entry.server);
  }

  private scan(): SshConfigHost[] {
    return configHosts().map((host) => ({
      ...host,
      existing:
        this.servers.find(
          (entry) =>
            entry.server.host === host.host &&
            entry.server.port === host.port &&
            entry.server.user === host.user,
        )?.server.id ?? null,
    }));
  }

  private import(params: Methods['sshServer.import']['params']): SshImportResult[] {
    const config = this.scan();
    // Jump hosts first, so the hosts behind them find them registered.
    const order = [...params.hosts].sort((a, b) => {
      const jumpsA = config.find((host) => host.alias === a.alias)?.jump ? 1 : 0;
      const jumpsB = config.find((host) => host.alias === b.alias)?.jump ? 1 : 0;
      return jumpsA - jumpsB;
    });
    const results = new Map<string, SshImportResult>();
    for (const wanted of order) {
      const host = config.find((candidate) => candidate.alias === wanted.alias);
      const fail = (code: ApiError['code'], message: string, extra?: Record<string, string>) =>
        results.set(wanted.alias, {
          alias: wanted.alias,
          server: null,
          error: apiError(code, message, extra),
        });
      if (!host) {
        fail('not_found', `${wanted.alias} is not in ~/.ssh/config`);
        continue;
      }
      if (host.existing) {
        fail('name_taken', `${wanted.alias} is registered`, { name: wanted.name ?? host.alias });
        continue;
      }
      let auth: SshAuthInput;
      switch (host.key) {
        case 'unreadable':
          fail('ssh_key_invalid', 'unreadable', {
            detail: `無法讀取 ${host.identityFile}：權限不足。`,
          });
          continue;
        case 'unsupported':
          fail('ssh_key_invalid', 'unsupported', { detail: '不支援 DSA 金鑰，請改用 ed25519。' });
          continue;
        case 'needsPassphrase':
          if (wanted.passphrase !== 'secret') {
            fail('ssh_key_passphrase_required', 'the key needs its passphrase');
            continue;
          }
          auth = { kind: 'keyFile', path: host.identityFile ?? '', passphrase: wanted.passphrase };
          break;
        case 'none':
          if (!wanted.password) {
            fail('invalid_request', 'a password is needed');
            continue;
          }
          auth = { kind: 'password', password: wanted.password };
          break;
        case 'ready':
          auth = { kind: 'keyFile', path: host.identityFile ?? '', passphrase: null };
          break;
      }
      let route: SshRoute = { kind: 'direct' };
      if (host.jump) {
        const jump = this.servers.find((entry) => entry.server.name === host.jump);
        if (!jump) {
          fail('invalid_request', `register ${host.jump} first`);
          continue;
        }
        route = { kind: 'jump', via: jump.server.id };
      }
      const known = host.knownHostKey ? hostKeyFor(`${host.host}:${host.port}`) : null;
      try {
        const server = this.add({
          name: wanted.name ?? host.alias,
          host: host.host,
          port: host.port,
          user: host.user,
          auth,
          route,
          hostKey: known?.line ?? null,
          note: '',
          accounts: params.accounts,
        });
        results.set(wanted.alias, { alias: wanted.alias, server, error: null });
      } catch (error) {
        results.set(wanted.alias, { alias: wanted.alias, server: null, error: toApiError(error) });
      }
    }
    return params.hosts.flatMap((host) => results.get(host.alias) ?? []);
  }

  private activityList(): SshServerActivity[] {
    return [...this.activity]
      .filter(([id]) => this.servers.some((entry) => entry.server.id === id))
      .map(([server, activity]) => ({ server, ...structuredClone(activity) }));
  }

  private closeForward(id: string): null {
    for (const activity of this.activity.values()) {
      const index = activity.forwards.findIndex((forward) => forward.id === id);
      if (index === -1) continue;
      activity.forwards.splice(index, 1);
      return null;
    }
    this.runtime.fail('not_found', `no forward ${id}`);
  }

  handlers(): Handlers {
    return {
      'sshServer.list': () => this.list(),
      'sshServer.add': (params) => this.add(params),
      'sshServer.update': (params) => this.update(params),
      'sshServer.remove': ({ server }) => this.remove(server),
      'sshServer.setAccess': ({ server, accounts }) => {
        const entry = this.find(server);
        entry.server.accounts = this.ordered(accounts);
        entry.server.updatedAt = this.runtime.timestamp();
        this.changed();
        return structuredClone(entry.server);
      },
      'sshServer.test': async (params) => {
        const result = this.test(params);
        // A real sign-in takes a moment; the card and the spinner have time to show.
        await this.runtime.sleep(Math.min(600, this.runtime.options.latency * 3));
        return result;
      },
      'sshServer.installKey': (params) => this.installKey(params),
      'sshServer.scanConfig': () => this.scan(),
      'sshServer.import': (params) => this.import(params),
      'sshServer.activity': () => this.activityList(),
      'sshServer.closeForward': ({ id }) => this.closeForward(id),
    };
  }

  private touch(id: string, change: (activity: Activity) => void): void {
    const activity = this.activity.get(id) ?? {
      connections: 0,
      jobs: 0,
      transfers: 0,
      terminals: 0,
      forwards: [],
      lastUsedAt: null,
    };
    change(activity);
    activity.lastUsedAt = this.runtime.timestamp();
    this.activity.set(id, activity);
  }

  /** A login shell on the server: refused like the daemon until its keys are trusted. */
  attachTerminal(params: OpenSshTerminal, handlers: TerminalHandlers): TerminalSession {
    const encoder = new TextEncoder();
    const decoder = new TextDecoder();
    let closed = false;
    let counted = false;
    let program: ReturnType<typeof createShellProgram> | null = null;
    let columns = params.tty.cols;

    const emit = (event: StreamEvent) => {
      if (!closed) handlers.onEvent(event);
    };
    const end = () => {
      program?.dispose();
      if (counted) {
        counted = false;
        this.touch(params.server, (activity) => {
          activity.terminals = Math.max(0, activity.terminals - 1);
          activity.connections = Math.max(0, activity.connections - 1);
        });
      }
    };
    const finish = (event: StreamEvent) => {
      emit(event);
      closed = true;
      end();
    };

    const begin = async () => {
      await this.runtime.sleep(Math.max(240, this.runtime.options.latency * 2));
      if (closed) return;
      const entry = this.servers.find((candidate) => candidate.server.id === params.server);
      if (!entry) {
        finish({ error: apiError('not_found', 'the server was removed') });
        return;
      }
      const problem =
        this.jumpProblem(entry.server.route) ??
        (entry.trusted === entry.presents.line
          ? null
          : apiError(
              entry.trusted ? 'ssh_host_key_changed' : 'ssh_host_key_unknown',
              'the host key is not the trusted one',
              {
                fingerprint: entry.presents.fingerprint,
                expected: entry.server.hostKey?.fingerprint ?? '',
              },
            ));
      if (problem) {
        finish({ error: problem });
        return;
      }
      if (!entry.keyInstalled) {
        finish({
          error: apiError('ssh_auth_failed', `${entry.server.user} may not sign in`, {
            user: entry.server.user,
          }),
        });
        return;
      }
      counted = true;
      this.touch(params.server, (activity) => {
        activity.terminals += 1;
        activity.connections += 1;
      });
      emit({ ready: {} });
      const { name, user } = entry.server;
      const home = user === 'root' ? '/root' : `/home/${user}`;
      const distro =
        softwareOf(entry.version) === 'debian'
          ? 'Debian GNU/Linux 12 (bookworm)'
          : 'Ubuntu 24.04.1 LTS (GNU/Linux 6.8.0-45-generic x86_64)';
      const banner = [
        `Welcome to ${distro}`,
        '',
        ` * Documentation:  https://help.ubuntu.com`,
        '',
        `Last login: ${new Date(Date.now() - 3 * 3600_000).toUTCString()} from 192.0.2.10`,
        '',
      ].join(NEWLINE);
      program = createShellProgram({
        write: (text) => {
          if (!closed) handlers.onData(encoder.encode(text));
        },
        exit: (code) => finish({ exit: { code } }),
        schedule: (milliseconds, task) => {
          this.runtime.schedule(milliseconds, () => {
            if (!closed) task();
          });
        },
        columns: () => columns,
        cwd: home,
        account: { name, command: name, email: null, proxyName: null, exitIp: null },
        login: { user, home, banner: `${banner}${NEWLINE}` },
      });
      program.start();
    };
    void begin();

    return {
      pasteImage: () =>
        Promise.reject(apiError('invalid_request', 'images cannot be pasted over SSH')),
      captureClipboardImage: () => Promise.resolve(null),
      write: (data) => {
        if (closed || !program) return;
        program.input(typeof data === 'string' ? data : decoder.decode(data));
      },
      resize: (cols) => {
        columns = cols;
        program?.resize();
      },
      ack: () => {},
      close: () => {
        if (closed) return;
        closed = true;
        end();
      },
    };
  }
}
