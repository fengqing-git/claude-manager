import type {
  StoreComment as Comment,
  StoreCommentAuthor as CommentAuthor,
  StoreOwnRating as MyRating,
  StoreReview as Review,
} from '../types';
import { MOCK_USER_ID } from './auth/session';
import { ratingOf, sampleBySlug } from './store/model';

const HOUR = 3_600_000;
const DAY = 24 * HOUR;

/** The member the mock signs in as. */
export const ME = { id: MOCK_USER_ID, name: 'Zoe' };

const TEAM: CommentAuthor = {
  id: '0b8f5e1c-3d2a-4f69-8e7b-5a4c3d2e1f00',
  name: 'Claude Manager 團隊',
  isAuthor: true,
  stars: null,
};

const people = {
  fish: { id: 'd4c3b2a1-f0e9-48d7-96c5-b4a392817060', name: '小魚' },
  owl: { id: '5a1e0c7d-2b9f-4c3e-8d6a-1f2e3d4c5b6a', name: '夜貓工程師' },
  rex: { id: '9c8b7a6f-5e4d-4c3b-8a29-1807f6e5d4c3', name: 'Rex 陳' },
  page: { id: '1d2c3b4a-5f6e-47d8-99ca-bbdc0e1f2a3b', name: '一頁書' },
  zhe: { id: '7e6d5c4b-3a29-4180-9f7e-6d5c4b3a2918', name: '阿哲' },
  masked: { id: '2f3e4d5c-6b7a-4891-8a0b-1c2d3e4f5a6b', name: 'm***' },
  lin: { id: '6a5b4c3d-2e1f-4a0b-9c8d-7e6f5a4b3c2d', name: '林語' },
  momo: { id: '3c4d5e6f-7a8b-49c0-8d1e-2f3a4b5c6d7e', name: 'Momo' },
} as const;

type Person = { id: string; name: string };

/** One plugin's community, as the store holds it. */
export interface CommunitySample {
  canRate: boolean;
  mine: MyRating | null;
  /** Counts of one to five stars, not counting the member's own. */
  stars: number[];
  /** Written reviews other than the member's own. */
  reviews: Review[];
  /** First-level comments and replies together; `root` ties a reply to its comment. */
  comments: Comment[];
  /** Taken off the store: everything answers `plugin_unavailable`. */
  unavailable?: boolean;
}

function author(person: Person, stars: number | null): CommentAuthor {
  return { id: person.id, name: person.name, isAuthor: false, stars };
}

let serial = 0;
function nextId(): string {
  serial += 1;
  return `c0mm3nt-${serial.toString(16).padStart(4, '0')}-4000-8000-${String(serial).padStart(12, '0')}`;
}

function comment(
  now: number,
  fields: Partial<Comment> & Pick<Comment, 'author' | 'text'> & { ago: number },
): Comment {
  const { ago, ...rest } = fields;
  return {
    id: nextId(),
    root: null,
    state: 'visible',
    replyTo: null,
    mine: false,
    likes: 0,
    liked: false,
    replies: 0,
    authorReplied: false,
    pinned: false,
    createdAt: new Date(now - ago).toISOString(),
    ...rest,
  };
}

function reply(now: number, root: Comment, fields: Parameters<typeof comment>[1]): Comment {
  return comment(now, { ...fields, root: root.id });
}

/** Sets each first-level comment's reply count and author flag from its replies. */
function settle(comments: Comment[]): Comment[] {
  for (const root of comments.filter((entry) => entry.root === null)) {
    const replies = comments.filter((entry) => entry.root === root.id && entry.state === 'visible');
    root.replies = replies.length;
    root.authorReplied = replies.some((entry) => entry.author?.isAuthor === true);
  }
  return comments;
}

const CHATTER = [
  '提醒門檻可以設到 10% 以下嗎？我習慣用到很底才換帳號。',
  '週報的長條圖如果能點進去看每天的細節就更好了。',
  '裝好之後側邊欄多了一條額度條，看起來很乾淨。',
  '請問帳號停止的時候，額度還會繼續更新嗎？',
  '用了一個禮拜，終於不用每天手動去算剩多少了。',
  '希望可以把提醒改成只在工作時間跳出來。',
  '英文介面的字有點長，額度條旁邊會被截掉。',
  'Claude 分析用量那個按鈕好用，幫我抓到一個一直在跑的排程。',
  '可以加一個「本週已用」的數字嗎？百分比以外也想看實際數量。',
  '深色模式現在很舒服，謝謝作者。',
  '四個帳號的顏色跟側邊欄一致，很好認。',
  '週一的摘要通知可以選擇時間嗎？',
];

const REVIEW_TEXTS = [
  '側邊欄的額度條很直覺，四個帳號一眼看完。',
  '提醒剛剛好，不會一直跳。',
  '週報很實用，終於知道哪個帳號最花額度。',
  '深色模式下的格線還可以再亮一點。',
  '少了自訂提醒時間，其他都很好。',
  '安裝之後什麼都不用設定就能用。',
  '比我自己寫的腳本好用太多。',
  '希望之後能匯出週報。',
];

/** 額度雷達: a pinned post, threads, a hidden comment of mine. */
function quotaRadar(now: number): CommunitySample {
  const pinned = comment(now, {
    author: TEAM,
    text: '謝謝大家的回饋！1.4.2 修好了深色模式下額度條看不清楚的問題，也加了「提醒門檻」設定（預設 15%）。有任何問題歡迎在這裡留言，我們每天都會看。',
    likes: 214,
    pinned: true,
    ago: 10 * DAY,
  });
  const fish = comment(now, {
    author: author(people.fish, 5),
    text: '同時管四個帳號，以前要一個一個點進去看剩多少，現在側邊欄一眼就知道哪個快用完了。提醒時機也抓得剛好，不會一直跳出來。',
    likes: 87,
    liked: true,
    ago: 3 * DAY,
  });
  const owl = comment(now, {
    author: author(people.owl, 3),
    text: '回報一個 bug：切到深色模式之後，週報圖表的格線幾乎看不到，只看得到長條。macOS 27.2，Claude Manager 0.1.58。',
    likes: 17,
    ago: 6 * DAY,
  });
  const rex = comment(now, {
    author: author(people.rex, 4),
    text: '建議功能：能不能把額度換算成「大概還能用幾小時」？百分比對我來說有點抽象，換成時間比較好安排工作。',
    likes: 15,
    ago: 4 * DAY,
  });
  const page = comment(now, {
    author: author(people.page, 5),
    text: '裝了之後才發現客服助理那個帳號一直在燒額度，原來是排程忘了關。光這點就值得了。',
    likes: 9,
    ago: 11 * DAY,
  });
  const plain = comment(now, {
    author: author(people.zhe, 4),
    text: '設定說明在 https://example.com/quota-radar ，*星號* 和 <b>標籤</b> 都照原樣顯示。\n\n第二段：換行也保留。',
    likes: 3,
    ago: 2 * DAY,
  });
  const gone = comment(now, {
    author: null,
    text: null,
    state: 'removed',
    likes: 0,
    ago: 8 * DAY,
  });
  const hidden = comment(now, {
    author: author(ME, null),
    text: '有人要一起團購方案嗎？私訊我。',
    state: 'hidden',
    mine: true,
    likes: 0,
    ago: 1 * DAY,
  });
  const mine = comment(now, {
    author: author(ME, null),
    text: '週報如果能選擇哪天寄出就更好了。',
    mine: true,
    likes: 5,
    ago: 5 * HOUR,
  });

  const threads: Comment[] = [
    reply(now, owl, {
      author: TEAM,
      text: '謝謝回報！1.4.2 已經把格線調亮，更新後重新開啟週報就會套用。如果還是看不清楚，麻煩到「意見回饋」附一張截圖給我們。',
      likes: 32,
      ago: 5 * DAY,
    }),
    reply(now, owl, {
      author: author(people.fish, 5),
      text: '我這邊更新到 1.4.2 之後格線就正常了，深色模式也比之前舒服。',
      likes: 6,
      ago: 5 * DAY - HOUR,
    }),
    reply(now, owl, {
      author: author(people.owl, 3),
      text: '真的耶，重開一次就好了，謝啦！',
      replyTo: { id: people.fish.id, name: people.fish.name },
      likes: 2,
      ago: 4 * DAY,
    }),
    reply(now, owl, {
      author: author(people.masked, null),
      text: '我也遇過，更新後要重新開啟週報才會套用。',
      replyTo: { id: people.owl.id, name: people.owl.name },
      likes: 1,
      ago: 3 * DAY,
    }),
    reply(now, owl, {
      author: author(people.momo, 5),
      text: '感謝分享，原來要重開。',
      likes: 0,
      ago: 2 * DAY,
    }),
    reply(now, rex, {
      author: TEAM,
      text: '好建議！我們正在試著依照過去 7 天的速度推算剩下的時間，下一版會先放在提示裡。',
      likes: 12,
      ago: 3 * DAY,
    }),
    ...Array.from({ length: 4 }, (_, index) =>
      reply(now, rex, {
        author: author(index % 2 ? people.lin : people.momo, 4),
        text: index % 2 ? '加一，換成時間比較好懂。' : '想要這個功能 +1',
        likes: index,
        ago: (2 - index * 0.3) * DAY,
      }),
    ),
    reply(now, gone, {
      author: author(people.page, 5),
      text: '樓上說的我這邊沒遇過，可能是代理伺服器的關係？',
      likes: 1,
      ago: 7 * DAY,
    }),
    reply(now, gone, {
      author: TEAM,
      text: '如果還會發生，麻煩告訴我們你用的代理伺服器類型。',
      likes: 4,
      ago: 7 * DAY - 2 * HOUR,
    }),
    ...Array.from({ length: 18 }, (_, index) =>
      reply(now, pinned, {
        author: author(index % 3 ? people.lin : people.zhe, index % 4 ? 5 : 4),
        text: CHATTER[index % CHATTER.length] ?? '',
        likes: (index * 3) % 7,
        ago: (9 - index * 0.4) * DAY,
      }),
    ),
    ...Array.from({ length: 12 }, (_, index) =>
      reply(now, fish, {
        author: author(index % 2 ? people.momo : people.rex, 5),
        text: index % 2 ? '同感，一眼就知道哪個快用完。' : '我也是管四個帳號，這個真的省時間。',
        likes: index % 5,
        ago: (3 - index * 0.2) * DAY,
      }),
    ),
  ];

  const chatter = Array.from({ length: 34 }, (_, index) =>
    comment(now, {
      author: author(
        [people.lin, people.momo, people.zhe, people.masked][index % 4] ?? people.lin,
        [5, 4, 5, null, 3][index % 5] ?? null,
      ),
      text: CHATTER[index % CHATTER.length] ?? '',
      likes: (index * 5) % 13,
      ago: (12 + index) * DAY + index * HOUR,
    }),
  );

  return {
    canRate: true,
    mine: null,
    stars: [12, 12, 24, 145, 1011],
    reviews: reviewsOf(now, 26),
    comments: settle([
      pinned,
      fish,
      owl,
      rex,
      page,
      plain,
      gone,
      hidden,
      mine,
      ...chatter,
      ...threads,
    ]),
  };
}

function reviewsOf(now: number, count: number): Review[] {
  const writers = [people.fish, people.owl, people.rex, people.page, people.lin, people.momo];
  return Array.from({ length: count }, (_, index) => {
    const at = new Date(now - (index * 1.7 + 0.2) * DAY).toISOString();
    return {
      user: {
        id: `${writers[index % writers.length]?.id.slice(0, -4)}${String(index).padStart(4, '0')}`,
        name: writers[index % writers.length]?.name ?? 'm***',
      },
      stars: [5, 5, 4, 3, 5, 4, 2, 5][index % 8] ?? 5,
      text: REVIEW_TEXTS[index % REVIEW_TEXTS.length] ?? '',
      mine: false,
      createdAt: at,
      updatedAt: at,
    };
  });
}

/** A plugin the member never installed: anyone may comment, only those who installed rate. */
function notInstalled(now: number): CommunitySample {
  return {
    canRate: false,
    mine: null,
    stars: [1, 0, 3, 9, 31],
    reviews: reviewsOf(now, 3),
    comments: settle([
      comment(now, {
        author: author(people.rex, 5),
        text: '每週一早上收到摘要，很方便。',
        likes: 4,
        ago: 2 * DAY,
      }),
    ]),
  };
}

/** A plugin the member rated with words. */
function ratedByMe(now: number): CommunitySample {
  const at = new Date(now - 2 * DAY).toISOString();
  return {
    canRate: true,
    mine: {
      stars: 5,
      text: '早上一打開就看得到天氣，很方便。',
      hidden: false,
      createdAt: at,
      updatedAt: at,
    },
    stars: [0, 1, 0, 2, 9],
    reviews: reviewsOf(now, 4),
    comments: settle([
      comment(now, {
        author: author(people.momo, 4),
        text: '可以換成攝氏嗎？',
        likes: 3,
        ago: 3 * DAY,
      }),
    ]),
  };
}

function fresh(): CommunitySample {
  return {
    canRate: true,
    mine: null,
    stars: [0, 0, 0, 0, 0],
    reviews: [],
    comments: [],
  };
}

/**
 * A plugin of the sample store: the ratings its page shows, no comments yet, and rating open
 * once it was installed.
 */
function fromStore(slug: string, wasInstalled: (slug: string) => boolean): CommunitySample {
  const plugin = sampleBySlug(slug);
  if (!plugin) return fresh();
  return {
    get canRate() {
      return wasInstalled(slug);
    },
    mine: null,
    stars: [...ratingOf(plugin).stars],
    reviews: [],
    comments: [],
  };
}

/**
 * Each plugin's starting community. Known slugs have one of their own; the sample store's plugins
 * start with the ratings their pages show, and any other slug starts empty, so every plugin page
 * shows something sensible.
 */
export function communitySample(
  slug: string,
  now: number,
  wasInstalled: (slug: string) => boolean = () => true,
): CommunitySample {
  switch (slug) {
    case 'quota-radar':
      return quotaRadar(now);
    case 'usage-weekly':
      return notInstalled(now);
    case 'weather-helper':
      return ratedByMe(now);
    case 'translate-polish':
      return { ...ratedByMe(now), mine: { ...(ratedByMe(now).mine as MyRating), hidden: true } };
    case 'retired-tool':
      return { ...fresh(), unavailable: true };
    default:
      return fromStore(slug, wasInstalled);
  }
}
