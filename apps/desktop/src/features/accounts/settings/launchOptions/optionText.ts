import type { TFunction } from 'i18next';
import { i18n } from '@/i18n';
import type { TranslationResource } from '@/i18n/resources';
import type { ClaudeLaunchOption } from '@/ipc/types';
import { isWindows } from '@/lib/platform';

type Items = TranslationResource['accountSettings']['launchOptions']['items'];
type KnownOption = keyof Items;
type ConfirmedOption = {
  [K in KnownOption]: Items[K] extends { confirmTitle: string } ? K : never;
}[KnownOption];
type NotedOption = {
  [K in KnownOption]: Items[K] extends { note: string } ? K : never;
}[KnownOption];
type WindowsNotedOption = {
  [K in KnownOption]: Items[K] extends { windows: { note: string } } ? K : never;
}[KnownOption];

export interface OptionText {
  label: string;
  description: string | null;
  /** What to know before turning it on, one short line each; empty for most options. */
  note: readonly string[];
  /** No words for this option (a newer daemon's): the label is what it adds. */
  isUnknown: boolean;
}

function isKnown(id: string): id is KnownOption {
  return i18n.exists(`accountSettings.launchOptions.items.${id}.label`);
}

function hasOwnConfirm(id: KnownOption): id is ConfirmedOption {
  return i18n.exists(`accountSettings.launchOptions.items.${id}.confirmTitle`);
}

function hasNote(id: KnownOption): id is NotedOption {
  return i18n.exists(`accountSettings.launchOptions.items.${id}.note`);
}

function hasWindowsNote(id: KnownOption): id is WindowsNotedOption {
  return i18n.exists(`accountSettings.launchOptions.items.${id}.windows.note`);
}

/** The note's lines, in Windows words where the Mac's would not fit. */
function noteLines(id: KnownOption, t: TFunction): string[] {
  if (isWindows() && hasWindowsNote(id)) {
    return t(`accountSettings.launchOptions.items.${id}.windows.note`).split('\n');
  }
  return hasNote(id) ? t(`accountSettings.launchOptions.items.${id}.note`).split('\n') : [];
}

/** What an option adds to a session as it would be typed: its variables, then its flags. */
export function additionsText(option: ClaudeLaunchOption): string {
  return [...option.env.map(({ name, value }) => `${name}=${value}`), ...option.flags].join(' ');
}

export function optionText(option: ClaudeLaunchOption, t: TFunction): OptionText {
  if (isKnown(option.id)) {
    return {
      label: t(`accountSettings.launchOptions.items.${option.id}.label`),
      description: t(`accountSettings.launchOptions.items.${option.id}.description`),
      note: noteLines(option.id, t),
      isUnknown: false,
    };
  }
  return {
    label: additionsText(option) || option.id,
    description: null,
    note: [],
    isUnknown: true,
  };
}

/** What to ask before turning on an option that lets Claude do more without asking. */
export function confirmText(option: ClaudeLaunchOption, t: TFunction) {
  if (isKnown(option.id) && hasOwnConfirm(option.id)) {
    return {
      title: t(`accountSettings.launchOptions.items.${option.id}.confirmTitle`),
      body: t(`accountSettings.launchOptions.items.${option.id}.confirmBody`),
    };
  }
  return {
    title: t('accountSettings.launchOptions.risky.title', { name: optionText(option, t).label }),
    body: t('accountSettings.launchOptions.risky.body'),
  };
}
