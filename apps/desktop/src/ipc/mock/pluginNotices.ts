import type { InstalledPlugin, InstalledPlugins, PluginNotice } from '../types';
import type { MockRuntime } from './runtime';

/**
 * `?pluginNotices=` previews plugins' notifications shortly after the window opens: `one`,
 * `stack` (five from one plugin, one from another) or `long` (as long as the daemon lets them be).
 */
export type PluginNoticesPreview = 'one' | 'stack' | 'long';

export function pluginNoticesPreviewFromUrl(): PluginNoticesPreview | null {
  if (typeof window === 'undefined') return null;
  const value = new URLSearchParams(window.location.search).get('pluginNotices');
  return value === 'one' || value === 'stack' || value === 'long' ? value : null;
}

type Sample = { slug: string; title: string; body: string; minutesAgo: number };

const ONE: Sample[] = [
  {
    slug: 'quota-radar',
    title: 'Work 本週額度已用 80%',
    body: '照目前的速度，週四下午就會用完。',
    minutesAgo: 0,
  },
];

/** Oldest first, as they would come. */
const STACK: Sample[] = [
  { slug: 'quota-radar', title: 'Research 額度已重置', body: '新的一週開始了。', minutesAgo: 42 },
  {
    slug: 'quota-radar',
    title: 'Work 本週額度已用 50%',
    body: '還有四天，用量正常。',
    minutesAgo: 30,
  },
  {
    slug: 'proxy-health',
    title: '東京節點變慢了',
    body: '最近十分鐘平均延遲 840 ms，已改走備用節點。',
    minutesAgo: 12,
  },
  {
    slug: 'quota-radar',
    title: 'Research 五小時額度快用完',
    body: '剩下不到 10%，14:20 恢復。',
    minutesAgo: 9,
  },
  {
    slug: 'quota-radar',
    title: 'Work 本週額度已用 70%',
    body: '比上週同一時間多用了 15%。',
    minutesAgo: 4,
  },
  {
    slug: 'quota-radar',
    title: 'Work 本週額度已用 80%',
    body: '照目前的速度，週四下午就會用完。\n可以把長任務排到週末，或先用 Research 帳號。',
    minutesAgo: 0,
  },
];

const LONG_BODY = [
  '已經把 128 段對話匯出成 Markdown，存在「文件／Claude 對話匯出／2026-12」資料夾裡。每段對話一個檔案，檔名是對話的標題加上日期；附加的圖片與檔案放在同名的子資料夾。',
  '有 3 段對話含有很長的程式碼區塊，已經照原樣保留，沒有換行或縮排上的改動。另外有 2 段對話的標題重複，已在檔名後面加上序號區分。',
  '原始連結：https://example.com/exports/2026-12/conversation-archive-with-a-really-long-name-that-never-breaks.md',
  '下次匯出會從今天之後的對話開始，不會重複匯出已經存在的檔案。如果想要重新匯出全部，請到插件的設定裡清除匯出紀錄，然後再按一次「全部匯出」。',
].join('\n\n');

const LONG: Sample[] = [
  {
    slug: 'proxy-health',
    title: '代理一切正常',
    body: '三個節點都在線上。',
    minutesAgo: 3,
  },
  {
    slug: 'chat-export',
    title: `匯出完成：${'所有帳號、所有資料夾與所有封存的對話，'.repeat(4)}`.slice(0, 100),
    body: LONG_BODY.repeat(2).slice(0, 1000),
    minutesAgo: 0,
  },
];

const SAMPLES: Record<PluginNoticesPreview, Sample[]> = { one: ONE, stack: STACK, long: LONG };

function noticeOf(plugin: InstalledPlugin, sample: Sample, now: number): PluginNotice {
  const page = plugin.placements[0]?.id;
  return {
    plugin: plugin.id,
    slug: plugin.slug,
    name: plugin.name,
    title: sample.title,
    body: sample.body,
    ...(page ? { page } : {}),
    at: new Date(now - sample.minutesAgo * 60_000).toISOString(),
  };
}

/** Sends the preview's notifications as the daemon would, once the window is up. */
export function previewPluginNotices(
  runtime: MockRuntime,
  preview: PluginNoticesPreview,
  installed: () => Promise<InstalledPlugins>,
): void {
  runtime.schedule(1200, () => {
    void installed().then(({ plugins }) => {
      const now = runtime.now();
      for (const sample of SAMPLES[preview]) {
        const plugin = plugins.find((candidate) => candidate.slug === sample.slug);
        if (plugin) runtime.emit({ event: 'plugin.notified', data: noticeOf(plugin, sample, now) });
      }
    });
  });
}
