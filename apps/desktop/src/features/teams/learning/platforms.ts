// Where work must run (docs/team-dispatch.md〈平台〉): a task's platform as its mark says it, the
// platforms Claude Manager can run checks on, and their order across the app.
import type { TFunction } from 'i18next';
import type { TaskPlatform, WorkPlatform } from '@/ipc/types';
import { isWindows } from '@/lib/platform';

/** Linux first (accounts' own), then this computer's kinds. */
export const PLATFORM_ORDER: readonly WorkPlatform[] = ['linux', 'mac', 'windows'];

/** Platforms by their own names, the same in every language. */
const NAMES: Readonly<Record<WorkPlatform, string>> = {
  linux: 'Linux',
  mac: 'Mac',
  windows: 'Windows',
};

export const platformName = (platform: WorkPlatform) => NAMES[platform];

/** A task's platform as its mark says it; null for `any`, which says nothing. */
export function taskPlatformName(platform: TaskPlatform | undefined, t: TFunction): string | null {
  if (!platform || platform === 'any') return null;
  return platform === 'linux_and_mac'
    ? t('teamsLearning.platform.linuxAndMac', { first: NAMES.linux, second: NAMES.mac })
    : platformName(platform);
}

/** What a task's platform asks, as a sentence for its tooltip and spoken label. */
export function taskPlatformWords(platform: TaskPlatform | undefined, t: TFunction): string | null {
  if (!platform || platform === 'any') return null;
  return platform === 'linux_and_mac'
    ? t('teamsLearning.platform.bothWords', { first: NAMES.linux, second: NAMES.mac })
    : t('teamsLearning.platform.oneWords', { platform: platformName(platform) });
}

/** This computer: a Mac, or a Windows PC. */
export function thisPlatform(): WorkPlatform {
  return isWindows() ? 'windows' : 'mac';
}

/** Where Claude Manager can run a check: in an account's Linux, and on this computer. */
export function runnablePlatforms(here: WorkPlatform = thisPlatform()): WorkPlatform[] {
  return PLATFORM_ORDER.filter((platform) => platform === 'linux' || platform === here);
}

export const byPlatform = (first: WorkPlatform, second: WorkPlatform) =>
  PLATFORM_ORDER.indexOf(first) - PLATFORM_ORDER.indexOf(second);
