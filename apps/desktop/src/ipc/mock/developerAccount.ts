import { checkLink, PROFILE_LINKS } from '@/features/plugins/developer/profile/profileLinks';
import type { Methods } from '../methods';
import {
  type ApplyAsDeveloper,
  DEVELOPER_KEY_SCOPES,
  type DevAccess,
  type DeveloperApplication,
  type DeveloperApplicationState,
  type DeveloperKey,
  type DeveloperKeyScope,
  type DeveloperProfile,
  type StoreDeveloper,
} from '../types';
import type { MockRuntime } from './runtime';
import { developerAvatarPath } from './store/developerAvatar';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

type AccountMethod = keyof Methods & `developer.${string}`;

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** `MAX_DEVELOPER_*` in cm-proto, and how often the store takes an application. */
const LIMITS = {
  displayName: 40,
  contact: 200,
  portfolio: 500,
  reason: 2000,
  keyName: 64,
  keyDays: 180,
  keys: 10,
  applicationsPerDay: 5,
};

/** How long the store's staff take in `?apply=approves`, and the daemon to ask again. */
const REVIEW_TAKES = 8000;
const RECHECK_TAKES = 2500;

const APPLY_MODES = ['none', 'pending', 'rejected', 'approved', 'approves'] as const;

/**
 * Where a member who is not a developer stands, from `?apply=`: `none` (never applied, the
 * default), `pending`, `rejected` (with the staff's note), `approved` (the store said yes; the
 * daemon has yet to ask again) or `approves` (pending, and approved a moment later in the browser
 * preview, as is any application sent there).
 */
export type ApplyMode = (typeof APPLY_MODES)[number];

export function applyModeFromUrl(): ApplyMode {
  if (typeof window === 'undefined') return 'none';
  const value = new URLSearchParams(window.location.search).get('apply');
  return APPLY_MODES.find((mode) => mode === value) ?? 'none';
}

const KEY_MODES = ['samples', 'empty', 'full'] as const;

/** A developer's keys, from `?devKeys=`: some of each state, none, or as many as can be in use. */
export type DevKeysMode = (typeof KEY_MODES)[number];

export function devKeysModeFromUrl(): DevKeysMode {
  if (typeof window === 'undefined') return 'samples';
  const value = new URLSearchParams(window.location.search).get('devKeys');
  return KEY_MODES.find((mode) => mode === value) ?? 'samples';
}

const PROFILE_MODES = ['samples', 'empty'] as const;

/** A developer's links and picture, from `?devProfile=`: some of each, or none yet. */
export type DevProfileMode = (typeof PROFILE_MODES)[number];

export function devProfileModeFromUrl(): DevProfileMode {
  if (typeof window === 'undefined') return 'samples';
  const value = new URLSearchParams(window.location.search).get('devProfile');
  return PROFILE_MODES.find((mode) => mode === value) ?? 'samples';
}

const EMPTY_PROFILE: DeveloperProfile = {
  website: null,
  support: null,
  privacy: null,
  avatar: null,
};

/** How long the store takes to make a picture again, in the browser preview. */
const AVATAR_TAKES = 900;

export interface MockDeveloperAccountOptions {
  /** Who the person is to the store as the app starts. */
  access: DevAccess;
  /** The daemon asks the store again, and developer mode hears the answer. */
  recheck: (access: DevAccess) => void;
  isStoreOpen: () => boolean;
  apply?: ApplyMode;
  keys?: DevKeysMode;
  profile?: DevProfileMode;
}

const SAMPLE_ANSWERS: ApplyAsDeveloper = {
  displayName: 'Zoe Lin',
  contact: 'zoe@example.com',
  portfolio: 'https://zoe-lin.example.com/',
  reason:
    '我用好幾個帳號在做專案，想把自己常用的額度提醒做成插件，分享給同樣情況的人。\n之後也想做一個整理對話紀錄的插件。',
};

const REJECTION_NOTE =
  '謝謝你的申請！目前看不到你做過的作品，補上 GitHub 或作品集的連結後，歡迎再申請一次。';

const SECRET_ALPHABET = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789';

function characters(text: string): number {
  return [...text].length;
}

function hasControl(text: string, allowed: readonly string[] = []): boolean {
  return [...text].some((character) => /\p{Cc}/u.test(character) && !allowed.includes(character));
}

function secret(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(40));
  const tail = [...bytes].map((byte) => SECRET_ALPHABET[byte % SECRET_ALPHABET.length]).join('');
  return `cmdk_${tail}`;
}

/**
 * The store's side of becoming a developer, and of a developer's keys, for the browser preview:
 * applying and the staff's answer, then keys that are told once and only listed afterwards.
 */
export class MockDeveloperAccount {
  private application: DeveloperApplication | null = null;
  private developer: StoreDeveloper | null = null;
  private keys: DeveloperKey[] = [];
  private profile: DeveloperProfile = EMPTY_PROFILE;
  /** Pictures sent so far: each gets a path of its own, as the store gives them. */
  private avatars = 0;
  /** When the person applied, for the store's daily limit. */
  private applied: number[] = [];
  private readonly approves: boolean;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly options: MockDeveloperAccountOptions,
  ) {
    const now = runtime.now();
    const mode = options.apply ?? applyModeFromUrl();
    this.approves = mode === 'approves';
    if (options.access === 'developer' || options.access === 'suspended') {
      this.application = this.sample('approved', now - 41 * DAY, now - 40 * DAY);
      this.developer = this.storeDeveloper(options.access === 'suspended');
      this.keys = sampleKeys(options.keys ?? devKeysModeFromUrl(), now);
      this.profile = this.sampleProfile(options.profile ?? devProfileModeFromUrl());
      return;
    }
    switch (mode) {
      case 'pending':
        this.application = this.sample('pending', now - 2 * DAY - 3 * HOUR, null);
        break;
      case 'approves':
        this.application = this.sample('pending', now - 20 * MINUTE, null);
        this.reviewLater();
        break;
      case 'rejected':
        this.application = this.sample('rejected', now - 6 * DAY, now - 4 * DAY, REJECTION_NOTE);
        break;
      case 'approved':
        this.application = this.sample('approved', now - 3 * DAY, now - 5 * MINUTE);
        this.developer = this.storeDeveloper(false);
        this.recheckLater();
        break;
      case 'none':
        break;
    }
  }

  handlers() {
    return {
      'developer.application': () => {
        this.needsStore();
        return this.state();
      },
      'developer.apply': this.apply,
      'developer.keys': () => {
        this.needsDeveloper();
        return this.listed();
      },
      'developer.createKey': this.createKey,
      'developer.revokeKey': this.revokeKey,
      'developer.profile': () => ({
        developer: { ...this.needsDeveloper() },
        profile: { ...this.profile },
      }),
      'developer.updateProfile': this.updateProfile,
      'developer.setAvatar': this.setAvatar,
      'developer.removeAvatar': () => {
        this.needsActiveDeveloper();
        this.profile = { ...this.profile, avatar: null };
        return { ...this.profile };
      },
    } satisfies { [M in AccountMethod]: Handler<M> };
  }

  // ── Samples ──

  private sample(
    state: DeveloperApplication['state'],
    created: number,
    decided: number | null,
    note: string | null = null,
  ): DeveloperApplication {
    return {
      id: crypto.randomUUID(),
      state,
      ...SAMPLE_ANSWERS,
      note,
      createdAt: new Date(created).toISOString(),
      decidedAt: decided === null ? null : new Date(decided).toISOString(),
    };
  }

  private storeDeveloper(suspended: boolean): StoreDeveloper {
    return {
      id: '0192f7a0-00d0-7000-8000-00000000d001',
      name: this.application?.displayName ?? SAMPLE_ANSWERS.displayName,
      tier: 'regular',
      suspended,
    };
  }

  // ── The store's answers ──

  private state(): DeveloperApplicationState {
    return { application: this.application, developer: this.developer };
  }

  private needsStore(): void {
    if (!this.options.isStoreOpen()) {
      this.runtime.fail('store_closed', 'the store is not open to this person');
    }
  }

  private needsDeveloper(): StoreDeveloper {
    this.needsStore();
    return (
      this.developer ??
      this.runtime.fail('not_developer', 'only developers at the store can do this', {
        reason: 'notDeveloper',
      })
    );
  }

  private apply: Handler<'developer.apply'> = (answers) => {
    this.needsStore();
    const sent = checkAnswers(answers, this.runtime);
    if (this.developer) {
      this.runtime.fail('already_developer', 'this person is a developer at the store already');
    }
    if (this.application?.state === 'pending') {
      this.runtime.fail('application_pending', 'an application is still waiting for the staff');
    }
    const now = this.runtime.now();
    this.applied = this.applied.filter((at) => now - at < DAY);
    if (this.applied.length >= LIMITS.applicationsPerDay) {
      const first = this.applied[0] ?? now;
      const seconds = Math.max(1, Math.ceil((first + DAY - now) / 1000));
      this.runtime.fail('rate_limited', 'too many applications today', {
        retryAfter: String(seconds),
      });
    }
    this.applied.push(now);
    this.application = {
      id: crypto.randomUUID(),
      state: 'pending',
      ...sent,
      note: null,
      createdAt: new Date(now).toISOString(),
      decidedAt: null,
    };
    if (this.approves) this.reviewLater();
    return this.state();
  };

  /** `?apply=approves`: the staff say yes a moment later, then the daemon asks again. */
  private reviewLater(): void {
    if (!this.runtime.options.live) return;
    this.runtime.schedule(REVIEW_TAKES, () => {
      if (this.application?.state !== 'pending') return;
      this.application = {
        ...this.application,
        state: 'approved',
        decidedAt: this.runtime.timestamp(),
      };
      this.developer = this.storeDeveloper(false);
      this.recheckLater();
    });
  }

  private recheckLater(): void {
    if (!this.runtime.options.live) return;
    this.runtime.schedule(RECHECK_TAKES, () => this.options.recheck('developer'));
  }

  // ── Profile ──

  private sampleProfile(mode: DevProfileMode): DeveloperProfile {
    if (mode === 'empty') return EMPTY_PROFILE;
    this.avatars += 1;
    return {
      website: 'https://zoe-lin.example.com/',
      support: 'https://zoe-lin.example.com/plugins/help',
      privacy: null,
      avatar: developerAvatarPath(this.avatars),
    };
  }

  private needsActiveDeveloper(): StoreDeveloper {
    const developer = this.needsDeveloper();
    if (developer.suspended) {
      this.runtime.fail('developer_suspended', 'the store suspended this developer');
    }
    return developer;
  }

  /** Links checked as the daemon checks them, which takes no address without its `https://`. */
  private updateProfile: Handler<'developer.updateProfile'> = (update) => {
    const next = { ...this.profile };
    for (const field of PROFILE_LINKS) {
      const text = update[field];
      if (text === undefined) continue;
      const check = checkLink(text);
      const hasScheme = text.trim() === '' || /^https:\/\//i.test(text.trim());
      if (check.kind === 'refuse' || !hasScheme) {
        this.runtime.fail('invalid_request', `${field} is not valid`, { field });
      }
      next[field] = check.kind === 'keep' ? check.link : null;
    }
    this.needsActiveDeveloper();
    this.profile = next;
    return { ...this.profile };
  };

  /**
   * The daemon reads the picture at the path; here its name stands in for what it holds: a GIF,
   * a name with `huge` or `wide` in it, or one without a picture's extension is refused unsent.
   */
  private setAvatar: Handler<'developer.setAvatar'> = async ({ file }) => {
    if (!file.startsWith('/')) {
      this.runtime.fail('invalid_request', 'file is not valid', { field: 'file' });
    }
    const name = file.split('/').pop()?.toLowerCase() ?? '';
    const reason = /huge/.test(name)
      ? 'tooLarge'
      : /wide/.test(name)
        ? 'tooWide'
        : /\.(png|jpe?g|webp)$/.test(name)
          ? null
          : 'notPicture';
    if (reason) {
      this.runtime.fail('avatar_invalid', 'the store cannot use this picture', { reason });
    }
    this.needsActiveDeveloper();
    if (this.runtime.options.live) await this.runtime.sleep(AVATAR_TAKES);
    this.avatars += 1;
    this.profile = { ...this.profile, avatar: developerAvatarPath(this.avatars) };
    return { ...this.profile };
  };

  // ── Keys ──

  /** Newest first, with what time did to each since it was made. */
  private listed(): DeveloperKey[] {
    const now = this.runtime.now();
    for (const key of this.keys) {
      if (key.state === 'active' && Date.parse(key.expiresAt) <= now) key.state = 'expired';
    }
    return [...this.keys].sort((a, b) => Date.parse(b.createdAt) - Date.parse(a.createdAt));
  }

  private createKey: Handler<'developer.createKey'> = ({ name, scopes, expiresInDays }) => {
    const developer = this.needsDeveloper();
    if (developer.suspended) {
      this.runtime.fail('developer_suspended', 'the store suspended this developer');
    }
    const trimmed = name.trim();
    if (characters(trimmed) === 0 || characters(trimmed) > LIMITS.keyName || hasControl(trimmed)) {
      this.runtime.fail('invalid_request', 'name is not valid', { field: 'name' });
    }
    const chosen = DEVELOPER_KEY_SCOPES.filter((scope: DeveloperKeyScope) =>
      scopes.includes(scope),
    );
    if (chosen.length === 0) {
      this.runtime.fail('invalid_request', 'scopes is not valid', { field: 'scopes' });
    }
    if (!Number.isInteger(expiresInDays) || expiresInDays < 1 || expiresInDays > LIMITS.keyDays) {
      this.runtime.fail('invalid_request', 'expiresInDays is not valid', {
        field: 'expiresInDays',
      });
    }
    if (this.listed().filter((key) => key.state === 'active').length >= LIMITS.keys) {
      this.runtime.fail('too_many_keys', 'as many keys in use as the store allows', {
        limit: String(LIMITS.keys),
      });
    }
    const now = this.runtime.now();
    const told = secret();
    const key: DeveloperKey = {
      id: crypto.randomUUID(),
      name: trimmed,
      prefix: told.slice(0, 11),
      scopes: chosen,
      expiresAt: new Date(now + expiresInDays * DAY).toISOString(),
      state: 'active',
      createdAt: new Date(now).toISOString(),
      lastUsedAt: null,
      lastUsedIp: null,
      revokedAt: null,
    };
    // The store keeps only what it lists; the key itself is told this once.
    this.keys.unshift(key);
    return { key: { ...key }, secret: told };
  };

  private revokeKey: Handler<'developer.revokeKey'> = ({ id }) => {
    this.needsDeveloper();
    const key =
      this.keys.find((known) => known.id === id) ??
      this.runtime.fail('not_found', 'no such key', { what: 'key', reference: id });
    if (key.state !== 'revoked') {
      key.state = 'revoked';
      key.revokedAt = this.runtime.timestamp();
    }
    return { ...key };
  };
}

/** What `developer.apply` sends on, as the daemon checks it first. */
function checkAnswers(answers: ApplyAsDeveloper, runtime: MockRuntime): ApplyAsDeveloper {
  const line = (field: 'displayName' | 'contact' | 'portfolio', text: string) => {
    const trimmed = text.trim();
    const count = characters(trimmed);
    if (count === 0 || count > LIMITS[field] || hasControl(trimmed)) {
      runtime.fail('invalid_request', `${field} is not valid`, { field });
    }
    return trimmed;
  };
  const portfolio = answers.portfolio?.trim() ?? '';
  const reason = answers.reason.trim();
  const reasonCount = characters(reason);
  if (reasonCount === 0 || reasonCount > LIMITS.reason || hasControl(reason, ['\n', '\t'])) {
    runtime.fail('invalid_request', 'reason is not valid', { field: 'reason' });
  }
  return {
    displayName: line('displayName', answers.displayName),
    contact: line('contact', answers.contact),
    portfolio: portfolio === '' ? null : line('portfolio', portfolio),
    reason,
  };
}

interface SampleKey {
  name: string;
  prefix: string;
  scopes: DeveloperKeyScope[];
  /** Days ago it was made, and how many it lasts. */
  made: number;
  lasts: number;
  /** Hours ago it was last used. */
  used: number | null;
  /** Days ago it was revoked. */
  revoked?: number;
}

const SAMPLE_KEYS: SampleKey[] = [
  {
    name: 'MacBook 上的 Claude Code',
    prefix: 'cmdk_7Hq2Lx',
    scopes: ['plugins:write', 'community:reply', 'stats:read'],
    made: 3,
    lasts: 90,
    used: 2,
  },
  {
    name: 'CI 自動發布',
    prefix: 'cmdk_Rf9a0P',
    scopes: ['plugins:write'],
    made: 20,
    lasts: 30,
    used: null,
  },
  {
    name: '舊筆電',
    prefix: 'cmdk_m2Kd8s',
    scopes: ['plugins:write', 'community:reply'],
    made: 60,
    lasts: 90,
    used: 16 * 24,
    revoked: 15,
  },
  {
    name: '看數據用',
    prefix: 'cmdk_Zp41tE',
    scopes: ['stats:read'],
    made: 120,
    lasts: 30,
    used: 95 * 24,
  },
];

function sampleKeys(mode: DevKeysMode, now: number): DeveloperKey[] {
  const samples: SampleKey[] =
    mode === 'empty'
      ? []
      : mode === 'full'
        ? Array.from({ length: LIMITS.keys }, (_, index) => ({
            name: `Claude Code ${index + 1}`,
            prefix: `cmdk_Full${String(index).padStart(2, '0')}`,
            scopes: ['plugins:write'],
            made: index + 1,
            lasts: 90,
            used: index === 0 ? 1 : null,
          }))
        : SAMPLE_KEYS;
  return samples.map((sample) => {
    const created = now - sample.made * DAY;
    const expires = created + sample.lasts * DAY;
    return {
      id: crypto.randomUUID(),
      name: sample.name,
      prefix: sample.prefix,
      scopes: sample.scopes,
      expiresAt: new Date(expires).toISOString(),
      state: sample.revoked !== undefined ? 'revoked' : expires <= now ? 'expired' : 'active',
      createdAt: new Date(created).toISOString(),
      lastUsedAt: sample.used === null ? null : new Date(now - sample.used * HOUR).toISOString(),
      lastUsedIp: sample.used === null ? null : '203.0.113.24',
      revokedAt:
        sample.revoked === undefined ? null : new Date(now - sample.revoked * DAY).toISOString(),
    };
  });
}
