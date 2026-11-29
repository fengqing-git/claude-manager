import type { Methods } from '../methods';
import type { AuthStatus, SharePage, SharePages } from '../types';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const MEBIBYTE = 1024 * 1024;
const LINK_BASE = 'https://cmc.moe';
const SLUG_ALPHABET = 'abcdefghijklmnopqrstuvwxyz0123456789';
const QUOTA_BYTES = 50 * MEBIBYTE;
const MAX_PAGES = 100;
const LONGEST_EXPIRY = 10 * 366 * DAY;

/**
 * What the share pages look like in the mock. `?sharePages=empty` starts with none, `=full`
 * with the allowance nearly used, `=unreachable` with the server out of reach.
 */
export type MockSharePagesMode = 'samples' | 'empty' | 'full' | 'unreachable';

function slug(): string {
  let text = '';
  for (let index = 0; index < 12; index += 1) {
    text += SLUG_ALPHABET[Math.floor(Math.random() * SLUG_ALPHABET.length)];
  }
  return text;
}

function statusOf(page: Pick<SharePage, 'enabled' | 'expiresAt'>, now: number) {
  if (!page.enabled) return 'disabled' as const;
  if (page.expiresAt !== null && Date.parse(page.expiresAt) <= now) return 'expired' as const;
  return 'active' as const;
}

interface Sample {
  title: string;
  slug: string;
  account: string | null;
  updatedAgo: number;
  createdAgo: number;
  bytes: number;
  files: number;
  enabled?: boolean;
  locked?: boolean;
  /** From now; negative for a link that already expired. */
  expiresIn?: number;
}

const SAMPLES: readonly Sample[] = [
  {
    title: '第三季營收報告',
    slug: 'k3v9q2m7x1ab',
    account: 'Work',
    updatedAgo: 2 * HOUR + 12 * MINUTE,
    createdAgo: 3 * DAY,
    bytes: 1_874_329,
    files: 6,
  },
  {
    title: '新版首頁設計提案',
    slug: 'p8d2w5n0c4ty',
    account: 'Personal',
    updatedAgo: 26 * HOUR,
    createdAgo: 4 * DAY,
    bytes: 3_356_211,
    files: 14,
    expiresIn: 5 * DAY + 3 * HOUR,
  },
  {
    title: 'API 遷移說明',
    slug: 'm1q7z3r9e6hs',
    account: 'Research',
    updatedAgo: 3 * DAY,
    createdAgo: 9 * DAY,
    bytes: 655_360,
    files: 3,
    enabled: false,
  },
  {
    title: '黑客松作品展示',
    slug: 'a5u0j8f2k7vx',
    account: 'Client A',
    updatedAgo: 8 * DAY,
    createdAgo: 12 * DAY,
    bytes: 4_823_449,
    files: 22,
    expiresIn: -2 * DAY,
  },
  {
    title: '雙十一優惠活動頁',
    slug: 'w4c6t1y9b3mg',
    account: null,
    updatedAgo: 15 * DAY,
    createdAgo: 15 * DAY,
    bytes: 942_080,
    files: 2,
    enabled: false,
    locked: true,
  },
];

function samplePage(sample: Sample, now: number): SharePage {
  const enabled = sample.enabled ?? true;
  const expiresAt =
    sample.expiresIn === undefined ? null : new Date(now + sample.expiresIn).toISOString();
  return {
    id: crypto.randomUUID(),
    url: `${LINK_BASE}/${sample.slug}`,
    title: sample.title,
    enabled,
    locked: sample.locked ?? false,
    status: statusOf({ enabled, expiresAt }, now),
    expiresAt,
    createdAt: new Date(now - sample.createdAgo).toISOString(),
    updatedAt: new Date(now - sample.updatedAgo).toISOString(),
    bytes: sample.bytes,
    files: sample.files,
    account: sample.account,
  };
}

/** Pages enough to fill most of the allowance, for the warning under the meter. */
function fullPages(now: number): SharePage[] {
  return Array.from({ length: 9 }, (_, index) =>
    samplePage(
      {
        title: `產品展示 ${index + 1}`,
        slug: slug(),
        account: index % 2 === 0 ? 'Work' : 'Personal',
        updatedAgo: (index + 1) * 5 * HOUR,
        createdAgo: (index + 2) * DAY,
        bytes: 5 * MEBIBYTE + index * 37_000,
        files: 18 + index,
      },
      now,
    ),
  );
}

/**
 * The person's share pages as the server keeps them; the daemon answers `sharePage.*` with them
 * once someone is signed in and the server can be reached, and says `sharePage.changed` after
 * every change, as the real one does.
 */
export class MockSharePages {
  private pages: SharePage[];
  private unreachable: boolean;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly authStatus: () => AuthStatus,
    mode: MockSharePagesMode = 'samples',
  ) {
    const now = runtime.now();
    this.unreachable = mode === 'unreachable';
    this.pages =
      mode === 'empty'
        ? []
        : mode === 'full'
          ? fullPages(now)
          : SAMPLES.map((sample) => samplePage(sample, now));
  }

  /** The account in `account`'s Claude publishes a page, as `publish_page` would. */
  publish(title: string, account: string | null): SharePage {
    const now = this.runtime.now();
    const stamp = new Date(now).toISOString();
    const page: SharePage = {
      id: crypto.randomUUID(),
      url: `${LINK_BASE}/${slug()}`,
      title,
      enabled: true,
      locked: false,
      status: 'active',
      expiresAt: null,
      createdAt: stamp,
      updatedAt: stamp,
      bytes: 412_908,
      files: 4,
      account,
    };
    this.pages.unshift(page);
    this.changed();
    return structuredClone(page);
  }

  /** The server stops answering, or answers again. */
  setReachable(isReachable: boolean): void {
    this.unreachable = !isReachable;
  }

  private changed(): void {
    this.runtime.emit({ event: 'sharePage.changed' });
  }

  private reach(): void {
    const status = this.authStatus();
    if (!status.user) this.runtime.fail('auth_required', 'sign in first');
    if (this.unreachable || status.offlineSince) {
      this.runtime.fail('server_unreachable', 'the server could not be reached');
    }
  }

  private find(id: string): SharePage {
    const page = this.pages.find((candidate) => candidate.id === id);
    return page ?? this.runtime.fail('not_found', `page ${id} was not found`, { reference: id });
  }

  private refresh(page: SharePage): SharePage {
    page.status = statusOf(page, this.runtime.now());
    return structuredClone(page);
  }

  private list(): SharePages {
    const now = this.runtime.now();
    const pages = [...this.pages]
      .map((page) => ({ ...page, status: statusOf(page, now) }))
      .sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt));
    return {
      pages,
      usage: {
        pages: pages.length,
        bytes: pages.reduce((sum, page) => sum + page.bytes, 0),
        quotaBytes: QUOTA_BYTES,
        maxPages: MAX_PAGES,
      },
    };
  }

  handlers() {
    return {
      'sharePage.list': () => {
        this.reach();
        return this.list();
      },
      'sharePage.setEnabled': ({ id, enabled }) => {
        this.reach();
        const page = this.find(id);
        if (enabled && page.locked) {
          this.runtime.fail('invalid_request', 'staff turned this page off', {
            reason: 'locked',
          });
        }
        if (page.enabled !== enabled) {
          page.enabled = enabled;
          this.changed();
        }
        return this.refresh(page);
      },
      'sharePage.setExpiry': ({ id, expiresAt }) => {
        this.reach();
        const page = this.find(id);
        if (expiresAt !== null) {
          const at = Date.parse(expiresAt);
          const now = this.runtime.now();
          if (Number.isNaN(at) || at <= now || at - now > LONGEST_EXPIRY) {
            this.runtime.fail('invalid_request', 'the expiry must be in the next ten years', {
              field: 'expiresAt',
            });
          }
        }
        page.expiresAt = expiresAt;
        this.changed();
        return this.refresh(page);
      },
      'sharePage.delete': ({ id }) => {
        this.reach();
        this.find(id);
        this.pages = this.pages.filter((page) => page.id !== id);
        this.changed();
        return null;
      },
    } satisfies {
      [M in keyof Methods as M extends `sharePage.${string}` ? M : never]: Handler<M>;
    };
  }
}

export function sharePagesMode(): MockSharePagesMode {
  if (typeof window === 'undefined') return 'samples';
  const mode = new URLSearchParams(window.location.search).get('sharePages');
  return mode === 'empty' || mode === 'full' || mode === 'unreachable' ? mode : 'samples';
}
