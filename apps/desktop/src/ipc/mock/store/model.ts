import type {
  Language,
  PluginAbilities,
  PluginAbility,
  StoreListing,
  StorePluginPage,
  StorePublisher,
  StorePublisherPage,
  StoreRatingStats,
  StoreVersion,
} from '../../types';
import { pluginIdOf } from '../pluginIds';
import { MORE_SAMPLES } from './moreSamples';
import {
  PUBLISHERS,
  type PublisherId,
  SAMPLES,
  type Sample,
  type SamplePublisher,
  type Text,
} from './samples';
import { connectSentence, DOES, SEES } from './sentences';

const DAY = 24 * 60 * 60 * 1000;
const DEFAULT_MIN_APP = '0.1.56';

export const ALL_SAMPLES: readonly Sample[] = [...SAMPLES, ...MORE_SAMPLES];

export function sampleBySlug(slug: string): Sample | undefined {
  return ALL_SAMPLES.find((sample) => sample.slug === slug);
}

/** Developers here wrote Traditional Chinese and English; the store falls back between them. */
export function textIn(value: Text, language: Language): string {
  return language === 'zh-TW' || language === 'zh-CN' ? value[0] : value[1];
}

export function idOf(sample: Sample): string {
  return pluginIdOf(sample.slug);
}

export function iconPathOf(sample: Sample): string | null {
  return sample.look[1] ? `icons/${sample.slug}.svg` : null;
}

export function shotPathsOf(sample: Sample): string[] {
  return Array.from(
    { length: sample.shots },
    (_, index) => `shots/${sample.slug}/${index + 1}.svg`,
  );
}

function dayAgo(days: number, now: number): string {
  return new Date(now - days * DAY).toISOString();
}

/** Ratings spread around the sample's average, so the bars and the average agree. */
export function ratingOf(sample: Sample): StoreRatingStats {
  if (!sample.rating) return { count: 0, average: null, stars: [0, 0, 0, 0, 0] };
  const [target, count] = sample.rating;
  const weights = [1, 2, 3, 4, 5].map((star) => Math.exp(-((star - (target + 0.3)) ** 2) / 1.1));
  const sum = weights.reduce((total, weight) => total + weight, 0);
  const stars = weights.map((weight) => Math.floor((weight / sum) * count));
  stars[4] = (stars[4] ?? 0) + count - stars.reduce((total, value) => total + value, 0);
  const average = stars.reduce((total, value, index) => total + value * (index + 1), 0) / count;
  return { count, average: Math.round(average * 100) / 100, stars };
}

interface Release {
  version: string;
  build: number;
  size: number;
  /** Days since it came out. */
  age: number;
}

/** Its newest five versions, newest first. */
function releasesOf(sample: Sample): Release[] {
  const [major = 1, minor = 0, patch = 0] = sample.version.split('.').map(Number);
  const releases: Release[] = [];
  let [a, b, c] = [major, minor, patch];
  let age = sample.age;
  for (let index = 0; index < 5; index += 1) {
    releases.push({
      version: `${a}.${b}.${c}`,
      build: 40 - index,
      size: Math.round(sample.kilobytes * 1024 * (1 - index * 0.04)),
      age,
    });
    age += 9 + ((index * 7) % 11);
    if (c > 0) c -= 1;
    else if (b > 0) [b, c] = [b - 1, 4];
    else if (a > 0) [a, b, c] = [a - 1, 3, 1];
    else break;
  }
  return releases;
}

/** When it first came to the store: its oldest version here. */
export function listedAtOf(sample: Sample, now: number): number {
  return now - (releasesOf(sample).at(-1)?.age ?? sample.age) * DAY;
}

/** What changed in `version`, in the developer's words. */
export function notesOf(sample: Sample, version: string, language: Language): string | null {
  const notes = sample.notes?.[version];
  return notes ? textIn(notes, language) : null;
}

export function versionsOf(sample: Sample, now: number, language: Language): StoreVersion[] {
  return releasesOf(sample).map(({ version, build, size, age }) => ({
    version,
    build,
    minApp: sample.minApp ?? DEFAULT_MIN_APP,
    size,
    publishedAt: dayAgo(age, now),
    notes: notesOf(sample, version, language),
  }));
}

function ability(
  scope: string,
  text: string,
  sample: Sample,
  language: Language,
  host: string | null = null,
): PluginAbility {
  const why = sample.why?.[host ?? scope];
  return { scope, host, text, why: why ? textIn(why, language) : null };
}

export function abilitiesOf(sample: Sample, language: Language): PluginAbilities {
  return {
    sees: (sample.sees ?? []).flatMap((scope) => {
      const sentence = SEES[scope];
      return sentence ? [ability(scope, sentence[language], sample, language)] : [];
    }),
    does: (sample.does ?? []).flatMap((scope) => {
      const sentence = DOES[scope];
      return sentence ? [ability(scope, sentence[language], sample, language)] : [];
    }),
    connects: (sample.hosts ?? []).map((host) =>
      ability('network', connectSentence(host)[language], sample, language, host),
    ),
  };
}

export function publisherOf(id: PublisherId, language: Language): StorePublisher {
  const publisher = PUBLISHERS[id];
  return { id, name: textIn(publisher.name, language), tier: publisher.tier };
}

export function avatarPathOf(id: PublisherId): string | null {
  const publisher: SamplePublisher = PUBLISHERS[id];
  return publisher.avatar ? `avatars/${id}.svg` : null;
}

function publisherPageOf(id: PublisherId, language: Language): StorePublisherPage {
  const publisher: SamplePublisher = PUBLISHERS[id];
  const theirs = ALL_SAMPLES.filter((sample) => sample.by === id);
  const rated = theirs.flatMap((sample) => (sample.rating ? [sample.rating[0]] : []));
  const average = rated.length
    ? Math.round((rated.reduce((total, value) => total + value, 0) / rated.length) * 100) / 100
    : null;
  return {
    ...publisherOf(id, language),
    plugins: theirs.length,
    average,
    avatar: avatarPathOf(id),
    website: publisher.website ?? null,
    support: publisher.support ?? null,
    privacy: publisher.privacy ?? null,
  };
}

/** What the store counts for a plugin: its ratings, and its comments with their replies. */
export interface StoreNumbers {
  rating: StoreRatingStats;
  comments: number;
}

/** The sample's own numbers, before anyone rates or comments. */
export function numbersOf(sample: Sample): StoreNumbers {
  return { rating: ratingOf(sample), comments: 0 };
}

export function listingOf(
  sample: Sample,
  language: Language,
  now: number,
  isInstalledHere: boolean,
  numbers: StoreNumbers = numbersOf(sample),
): StoreListing {
  const { rating } = numbers;
  return {
    id: idOf(sample),
    slug: sample.slug,
    name: textIn(sample.name, language),
    summary: textIn(sample.summary, language),
    icon: iconPathOf(sample),
    kind: sample.kind,
    native: false,
    categories: [...sample.categories],
    publisher: publisherOf(sample.by, language),
    version: sample.version,
    build: 40,
    minApp: sample.minApp ?? DEFAULT_MIN_APP,
    support: sample.support ?? 'supported',
    size: sample.kilobytes * 1024,
    publishedAt: dayAgo(sample.age, now),
    installs: sample.installs,
    rating: { count: rating.count, average: rating.average },
    maintenance: sample.maintenance ?? false,
    maintenanceNote:
      sample.maintenance && sample.maintenanceNote
        ? textIn(sample.maintenanceNote, language)
        : null,
    installed: isInstalledHere,
  };
}

export function pageOf(
  sample: Sample,
  language: Language,
  now: number,
  installedVersion: string | null,
  numbers: StoreNumbers = numbersOf(sample),
): StorePluginPage {
  const listing = listingOf(sample, language, now, installedVersion !== null, numbers);
  return {
    ...listing,
    language,
    description: sample.description ? textIn(sample.description, language) : null,
    screenshots: shotPathsOf(sample),
    captions: shotPathsOf(sample).map((_, index) => {
      const caption = sample.captions?.[index];
      return caption ? textIn(caption, language) : null;
    }),
    publisher: publisherPageOf(sample.by, language),
    comments: numbers.comments,
    rating: numbers.rating,
    abilities: abilitiesOf(sample, language),
    versions: versionsOf(sample, now, language),
    mine: {
      installed: installedVersion !== null,
      here: installedVersion,
      canRate: installedVersion !== null,
      rating: null,
    },
  };
}
