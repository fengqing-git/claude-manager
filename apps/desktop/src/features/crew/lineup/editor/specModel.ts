// The parts a task spec for this card should have, and the handbook sections sent with it.
import type { TFunction } from 'i18next';
import type { CrewMember } from '@/ipc/types';
import { charLength, MAX_TEMPLATE_CHARS, MAX_TEMPLATE_PARTS } from '../model/limits';

const FENCES = ['```', '~~~'];

/** Section names are one when the daemon takes them as one: case and leading `#` aside. */
export function sectionKey(name: string): string {
  return name.trim().replace(/^#+/, '').trim().toLowerCase();
}

/** The handbook's level-2 headings in order, once each, read as the daemon reads them. */
export function headingsOf(handbook: string): string[] {
  const found = new Map<string, string>();
  let fence: string | undefined;
  for (const line of handbook.split(/\r?\n/)) {
    const start = line.trimStart();
    if (fence !== undefined) {
      if (start.startsWith(fence)) fence = undefined;
      continue;
    }
    fence = FENCES.find((mark) => start.startsWith(mark));
    if (!line.startsWith('## ')) continue;
    const heading = line.slice(3).trim().replace(/#+$/, '').trim();
    const key = sectionKey(heading);
    if (key && !found.has(key)) found.set(key, heading);
  }
  return [...found.values()];
}

export type PartProblem = 'taken' | 'tooLong' | 'full';

/** Why `text` cannot join `parts`; an empty one is no problem and is not added. */
export function partProblem(text: string, parts: readonly string[]): PartProblem | null {
  const part = text.trim();
  if (part === '') return null;
  if (parts.length >= MAX_TEMPLATE_PARTS) return 'full';
  if (charLength(part) > MAX_TEMPLATE_CHARS) return 'tooLong';
  return parts.includes(part) ? 'taken' : null;
}

export interface SectionChoice {
  name: string;
  isChosen: boolean;
  /** Chosen, but the handbook no longer has it. */
  isGone: boolean;
}

export function sectionChoices(
  headings: readonly string[],
  chosen: readonly string[],
): SectionChoice[] {
  const picked = new Set(chosen.map(sectionKey));
  const there = new Set(headings.map(sectionKey));
  return [
    ...headings.map((name) => ({ name, isChosen: picked.has(sectionKey(name)), isGone: false })),
    ...chosen
      .filter((name) => !there.has(sectionKey(name)))
      .map((name) => ({ name, isChosen: true, isGone: true })),
  ];
}

/** The card's row: whose parts, and how many handbook sections go with its tasks. */
export function specSummary(
  t: TFunction,
  { specTemplate, handbookSections }: Pick<CrewMember, 'specTemplate' | 'handbookSections'>,
): string {
  const parts = specTemplate?.length ?? 0;
  const sections = handbookSections?.length ?? 0;
  return [
    parts > 0
      ? t('crewPanels.spec.summaryCustom', { count: parts })
      : t('crewPanels.spec.summaryUsual'),
    ...(sections > 0 ? [t('crewPanels.spec.summarySections', { count: sections })] : []),
  ].join(' · ');
}
