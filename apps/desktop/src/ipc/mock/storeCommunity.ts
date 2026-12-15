import { tidyText } from '@/features/store/community/memberText';
import { DaemonError } from '../errors';
import type {
  StoreComment as Comment,
  StoreCommentSort as CommentSort,
  ErrorCode,
  StoreCommentLikes as LikeState,
  StoreOwnRating as MyRating,
  StoreRatingState as RatingState,
  StoreReview as Review,
} from '../types';
import type { StoreNumbers } from './store/model';
import { type CommunitySample, communitySample, ME } from './storeCommunitySamples';

/**
 * How the store answers, for previewing each state in the browser: `?community=offline`,
 * `limited` (every write is refused as too frequent) or `closed`.
 */
export type CommunityMode = 'normal' | 'offline' | 'limited' | 'closed';

export function communityModeFromUrl(): CommunityMode {
  if (typeof window === 'undefined') return 'normal';
  const mode = new URLSearchParams(window.location.search).get('community');
  return mode === 'offline' || mode === 'limited' || mode === 'closed' ? mode : 'normal';
}

const PAGE = 20;

function fail(code: ErrorCode, message: string, params?: Record<string, string>): never {
  throw new DaemonError({ code, message, ...(params ? { params } : {}) });
}

interface Page<T> {
  items: T[];
  next: string | null;
}

function cursorOf(offset: number): string {
  return btoa(JSON.stringify({ offset }));
}

function offsetOf(cursor: string | undefined): number {
  if (!cursor) return 0;
  try {
    const { offset } = JSON.parse(atob(cursor)) as { offset: unknown };
    if (typeof offset === 'number' && offset >= 0) return offset;
  } catch {
    // Falls through to the store's answer for a cursor it did not give.
  }
  return fail('invalid_request', 'unknown cursor', { field: 'cursor' });
}

function pageOf<T>(items: readonly T[], cursor: string | undefined): Page<T> {
  const offset = offsetOf(cursor);
  const end = offset + PAGE;
  return { items: items.slice(offset, end), next: end < items.length ? cursorOf(end) : null };
}

type Params = Record<string, unknown>;

/** The store's ratings and comments, answering as the daemon passes them on. */
export class MockStoreCommunity {
  private readonly plugins = new Map<string, CommunitySample>();

  constructor(
    private readonly now: () => number = () => Date.now(),
    /** The store answers only members signed in. */
    private readonly isSignedIn: () => boolean = () => true,
    public mode: CommunityMode = communityModeFromUrl(),
    /** Rating needs the plugin installed once; a store plugin's sample asks this. */
    private readonly wasInstalled: (slug: string) => boolean = () => true,
  ) {}

  /** The plugin's community, as a test or the preview page wants it to start. */
  seed(slug: string, sample: CommunitySample): void {
    this.plugins.set(slug, sample);
  }

  private sampleOf(slug: string): CommunitySample {
    let sample = this.plugins.get(slug);
    if (!sample) {
      sample = communitySample(slug, this.now(), this.wasInstalled);
      this.plugins.set(slug, sample);
    }
    return sample;
  }

  /** What the store's own pages count for `slug`, whoever asks: its ratings and comments. */
  summary(slug: string): StoreNumbers {
    const sample = this.sampleOf(slug);
    return {
      rating: this.ratingState(sample).rating,
      comments: sample.comments.filter((entry) => entry.state === 'visible').length,
    };
  }

  private plugin(slug: unknown): CommunitySample {
    if (typeof slug !== 'string' || slug.length === 0) fail('invalid_request', 'slug missing');
    if (!this.isSignedIn()) fail('auth_required', 'sign in first');
    if (this.mode === 'offline') fail('server_unreachable', 'the store cannot be reached');
    if (this.mode === 'closed') fail('store_closed', 'the store is not open to this member');
    const sample = this.sampleOf(slug);
    if (sample.unavailable)
      fail('plugin_unavailable', 'taken off the store', { reason: 'delisted' });
    return sample;
  }

  private write(): void {
    if (this.mode === 'limited') fail('rate_limited', 'too many requests', { retryAfter: '42' });
  }

  private ratingState(sample: CommunitySample): RatingState {
    const stars = [...sample.stars];
    if (sample.mine && !sample.mine.hidden) {
      stars[sample.mine.stars - 1] = (stars[sample.mine.stars - 1] ?? 0) + 1;
    }
    const count = stars.reduce((sum, value) => sum + value, 0);
    const total = stars.reduce((sum, value, index) => sum + value * (index + 1), 0);
    return {
      canRate: sample.canRate,
      mine: sample.mine ? { ...sample.mine } : null,
      rating: {
        count,
        average: count === 0 ? null : Math.round((total / count) * 100) / 100,
        stars,
      },
    };
  }

  private visibleTo(entry: Comment, all: readonly Comment[]): boolean {
    if (entry.state === 'hidden') return entry.mine;
    if (entry.state === 'removed') {
      return all.some((other) => other.root === entry.id && other.state === 'visible');
    }
    return true;
  }

  private find(id: unknown): { sample: CommunitySample; entry: Comment } {
    for (const sample of this.plugins.values()) {
      const entry = sample.comments.find((candidate) => candidate.id === id);
      if (entry) return { sample, entry };
    }
    return fail('not_found', 'no such comment', { what: 'comment' });
  }

  private comments({ slug, sort, root, cursor }: Params): Page<Comment> {
    const sample = this.plugin(slug);
    const all = sample.comments;
    if (typeof root === 'string') {
      const parent = all.find((entry) => entry.id === root && entry.root === null);
      if (!parent) fail('invalid_request', 'not a first-level comment', { field: 'root' });
      const replies = all
        .filter((entry) => entry.root === root && this.visibleTo(entry, all))
        .sort((a, b) => a.createdAt.localeCompare(b.createdAt));
      return pageOf(replies, cursor as string | undefined);
    }
    const order = (sort ?? 'hot') as CommentSort;
    if (order !== 'hot' && order !== 'new') fail('invalid_request', 'bad sort', { field: 'sort' });
    const roots = all.filter((entry) => entry.root === null && this.visibleTo(entry, all));
    const pinned = roots.find((entry) => entry.pinned);
    const rest = roots
      .filter((entry) => entry !== pinned)
      .sort((a, b) =>
        order === 'hot' && a.likes !== b.likes
          ? b.likes - a.likes
          : b.createdAt.localeCompare(a.createdAt),
      );
    const page = pageOf(rest, cursor as string | undefined);
    if (pinned && !cursor) page.items.unshift(pinned);
    return page;
  }

  private post({ slug, text, parent }: Params): Comment {
    const sample = this.plugin(slug);
    this.write();
    const body = tidyText(typeof text === 'string' ? text : '');
    if ([...body].length === 0 || [...body].length > 1000) {
      fail('invalid_request', 'text length', { field: 'text' });
    }
    let root: Comment | null = null;
    let replyTo: Comment['replyTo'] = null;
    if (typeof parent === 'string') {
      const target = sample.comments.find((entry) => entry.id === parent);
      if (target?.state !== 'visible') {
        fail('not_found', 'no such comment', { what: 'comment' });
      }
      root = target.root
        ? (sample.comments.find((entry) => entry.id === target.root) ?? null)
        : target;
      if (target.root && target.author)
        replyTo = { id: target.author.id, name: target.author.name };
      if (!root) fail('not_found', 'no such comment', { what: 'comment' });
    }
    const created: Comment = {
      id: crypto.randomUUID(),
      root: root?.id ?? null,
      state: 'visible',
      author: {
        id: ME.id,
        name: ME.name,
        isAuthor: false,
        stars: sample.mine && !sample.mine.hidden ? sample.mine.stars : null,
      },
      text: body,
      replyTo,
      mine: true,
      likes: 0,
      liked: false,
      replies: 0,
      authorReplied: false,
      pinned: false,
      createdAt: new Date(this.now()).toISOString(),
    };
    sample.comments.push(created);
    if (root) root.replies += 1;
    return created;
  }

  private like({ comment, liked }: Params): LikeState {
    const { sample, entry } = this.find(comment);
    this.plugin(this.slugOf(sample));
    this.write();
    if (entry.state !== 'visible') fail('not_found', 'no such comment', { what: 'comment' });
    if (entry.liked !== (liked === true)) {
      entry.liked = liked === true;
      entry.likes += entry.liked ? 1 : -1;
    }
    return { likes: entry.likes, liked: entry.liked };
  }

  private slugOf(sample: CommunitySample): string {
    for (const [slug, candidate] of this.plugins) if (candidate === sample) return slug;
    return '';
  }

  private remove({ comment }: Params): null {
    let found: { sample: CommunitySample; entry: Comment } | null = null;
    try {
      found = this.find(comment);
    } catch {
      // Deleting again answers the same.
      return null;
    }
    // Someone else's comment is not the member's to remove: as if it were not there.
    if (!found.entry.mine) fail('not_found', 'no such comment', { what: 'comment' });
    const { sample, entry } = found;
    sample.comments = sample.comments.filter((other) => other !== entry);
    if (entry.root === null && sample.comments.some((other) => other.root === entry.id)) {
      sample.comments.push({ ...entry, state: 'removed', author: null, text: null, mine: false });
    }
    const root = sample.comments.find((other) => other.id === entry.root);
    if (root && entry.state === 'visible') root.replies = Math.max(0, root.replies - 1);
    return null;
  }

  private setRating({ slug, stars, text }: Params): RatingState {
    const sample = this.plugin(slug);
    if (!sample.canRate) fail('plugin_not_installed', 'install it to rate');
    this.write();
    if (typeof stars !== 'number' || !Number.isInteger(stars) || stars < 1 || stars > 5) {
      fail('invalid_request', 'stars', { field: 'stars' });
    }
    const body = typeof text === 'string' ? tidyText(text) : '';
    if ([...body].length > 500) fail('invalid_request', 'text length', { field: 'text' });
    const at = new Date(this.now()).toISOString();
    const mine: MyRating = {
      stars,
      text: body || null,
      // Rewriting a hidden rating keeps it hidden.
      hidden: sample.mine?.hidden ?? false,
      createdAt: sample.mine?.createdAt ?? at,
      updatedAt: at,
    };
    sample.mine = mine;
    return this.ratingState(sample);
  }

  private reviews({ slug, cursor }: Params): Page<Review> {
    const sample = this.plugin(slug);
    const own: Review[] =
      sample.mine && !sample.mine.hidden && sample.mine.text
        ? [
            {
              user: { id: ME.id, name: ME.name },
              stars: sample.mine.stars,
              text: sample.mine.text,
              mine: true,
              createdAt: sample.mine.createdAt,
              updatedAt: sample.mine.updatedAt,
            },
          ]
        : [];
    const all = [...own, ...sample.reviews].sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
    return pageOf(all, cursor as string | undefined);
  }

  handlers(): Record<string, (params: unknown) => unknown> {
    return {
      'store.rating': (params) => this.ratingState(this.plugin((params as Params).slug)),
      'store.setRating': (params) => this.setRating(params as Params),
      'store.removeRating': (params) => {
        const sample = this.plugin((params as Params).slug);
        this.write();
        sample.mine = null;
        return this.ratingState(sample);
      },
      'store.ratings': (params) => this.reviews(params as Params),
      'store.comments': (params) => this.comments(params as Params),
      'store.addComment': (params) => this.post(params as Params),
      'store.likeComment': (params) => this.like(params as Params),
      'store.removeComment': (params) => this.remove(params as Params),
      'store.report': () => {
        if (!this.isSignedIn()) fail('auth_required', 'sign in first');
        if (this.mode === 'offline') fail('server_unreachable', 'the store cannot be reached');
        this.write();
        return null;
      },
    };
  }
}
