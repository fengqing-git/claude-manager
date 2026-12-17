import type { Language, PluginGrantEnd, PluginGrantRecord, PluginGrantRefusal } from '../types';
import { pluginIdOf } from './pluginIds';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** The sample plugin that holds sessions, named in the app's language as the daemon does. */
const SLUG = 'side-by-side';
const NAMES: Record<Language, string> = {
  'zh-TW': '並肩工作',
  'zh-CN': '并肩工作',
  en: 'Side by Side',
  ja: 'ならんで作業',
};

export function sampleGrantPlugin(language: Language) {
  return { plugin: pluginIdOf(SLUG), slug: SLUG, name: NAMES[language] };
}

export const SAMPLE_PEER = {
  peerLabel: 'Mia Chen',
  peerDetail: 'mia@example.com · MacBook Pro',
};

interface Sample {
  who: string;
  /** How long ago it was asked for. */
  ago: number;
  /** How long it took to answer, to connect after that, and how long it lasted. */
  answered?: number;
  connected?: number;
  lasted: number;
  connections?: number;
  refused?: PluginGrantRefusal[];
}

/** Every way a session ends that this app has words for. */
export type MockGrantEnd = Exclude<PluginGrantEnd, 'other'>;

/** One of each, newest first. */
const SAMPLES: Record<MockGrantEnd, Sample> = {
  byPerson: {
    who: 'Mia Chen',
    ago: 3 * HOUR,
    answered: 8_000,
    connected: 21_000,
    lasted: 47 * MINUTE,
    connections: 3,
    refused: [
      { method: 'instance.delete', count: 2 },
      { method: 'plugin.*', count: 1 },
    ],
  },
  byPlugin: {
    who: '林家豪',
    ago: DAY + 2 * HOUR,
    answered: 5_000,
    connected: 12_000,
    lasted: 12 * MINUTE,
    connections: 2,
  },
  refused: { who: '王小芸', ago: DAY + 5 * HOUR, lasted: 9_000 },
  unanswered: { who: 'Mia Chen', ago: 2 * DAY, lasted: 90_000 },
  unused: { who: '佐藤 遥', ago: 3 * DAY, answered: 11_000, lasted: 30 * MINUTE },
  timeLimit: {
    who: '林家豪',
    ago: 5 * DAY,
    answered: 4_000,
    connected: 9_000,
    lasted: 8 * HOUR - 13_000,
    connections: 14,
    refused: [{ method: 'update.download', count: 1 }],
  },
  failed: { who: 'Mia Chen', ago: 6 * DAY, lasted: 6_000 },
  pluginStopped: {
    who: '王小芸',
    ago: 9 * DAY,
    answered: 7_000,
    connected: 15_000,
    lasted: 3 * MINUTE,
    connections: 1,
  },
  pluginUpdated: {
    who: '林家豪',
    ago: 11 * DAY,
    answered: 12_000,
    connected: 10_000,
    lasted: 26 * MINUTE,
    connections: 2,
  },
  pluginDisabled: {
    who: 'Mia Chen',
    ago: 14 * DAY,
    answered: 5_000,
    connected: 8_000,
    lasted: 5 * MINUTE,
    connections: 1,
  },
  pluginRemoved: { who: '佐藤 遥', ago: 16 * DAY, answered: 5_000, lasted: 2 * MINUTE },
  pluginBlocked: { who: '王小芸', ago: 20 * DAY, answered: 5_000, lasted: 4 * MINUTE },
  signedOut: {
    who: '林家豪',
    ago: 24 * DAY,
    answered: 9_000,
    connected: 14_000,
    lasted: 18 * MINUTE,
    connections: 4,
    refused: [{ method: 'proxy.update', count: 3 }],
  },
  appClosed: {
    who: '王小芸',
    ago: 28 * DAY,
    answered: 7_000,
    connected: 12_000,
    lasted: 9 * MINUTE,
    connections: 1,
  },
  daemonStopped: {
    who: 'Mia Chen',
    ago: 31 * DAY,
    answered: 6_000,
    connected: 11_000,
    lasted: 65 * MINUTE,
    connections: 2,
  },
};

export const MOCK_GRANT_ENDS = Object.keys(SAMPLES) as MockGrantEnd[];

/** The sessions of the last weeks, newest first. */
export function sampleGrantRecords(now: number, language: Language): PluginGrantRecord[] {
  return MOCK_GRANT_ENDS.map((reason) => {
    const sample = SAMPLES[reason];
    const requested = now - sample.ago;
    const allowed = sample.answered === undefined ? null : requested + sample.answered;
    const started =
      allowed === null || sample.connected === undefined ? null : allowed + sample.connected;
    const ended = (started ?? allowed ?? requested) + sample.lasted;
    return {
      id: `grant-sample-${reason}`,
      ...sampleGrantPlugin(language),
      peerLabel: sample.who,
      requestedAt: new Date(requested).toISOString(),
      ...(allowed === null ? {} : { allowedAt: new Date(allowed).toISOString() }),
      ...(started === null ? {} : { startedAt: new Date(started).toISOString() }),
      endedAt: new Date(ended).toISOString(),
      reason,
      connections: sample.connections ?? 0,
      refused: sample.refused ?? [],
    };
  });
}
