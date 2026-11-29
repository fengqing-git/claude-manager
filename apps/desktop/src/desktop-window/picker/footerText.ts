import type { TFunction } from 'i18next';
import { isWithin } from '@/lib/paths';
import type { FooterNote, FooterProblem } from './PickerFooter';
import { type ErrorContext, pickerErrorText } from './pickerErrors';
import { answerReplacing, answerWithOuter, type Folder, type Location } from './pickerState';
import { PICKER_LIMITS, type PickerAnswer, type Places } from './pickerWire';
import type { AcceptProblem } from './usePicker';

export interface NoteInput {
  location: Location;
  places: Places;
  chosen: Folder[];
  shares: boolean;
  isOverLimit: boolean;
}

/** What choosing means: that it shares, that it is shared already or read-only, or Linux's. */
export function footerNote(
  { location, places, chosen, shares, isOverLimit }: NoteInput,
  t: TFunction,
): FooterNote | null {
  if (chosen.length === 0) return null;
  if (isOverLimit) {
    return {
      tone: 'limit',
      text: t('desktopPicker.footer.tooMany', { max: PICKER_LIMITS.chosen }),
    };
  }
  const many = chosen.length > 1;
  if (location.section === 'linux') {
    return {
      tone: 'linux',
      text: t(many ? 'desktopPicker.footer.linuxMany' : 'desktopPicker.footer.linux'),
      path: many ? undefined : chosen[0]?.path,
    };
  }
  const { account } = places;
  if (shares) {
    const key = many ? 'desktopPicker.footer.willShareMany' : 'desktopPicker.footer.willShare';
    return { tone: 'share', text: t(key, { account }) };
  }
  const isReadOnly = chosen.some((folder) =>
    places.shared.some((shared) => shared.readOnly && isWithin(folder.path, shared.path)),
  );
  if (isReadOnly && !many) {
    return { tone: 'readOnly', text: t('desktopPicker.footer.readOnly', { account }) };
  }
  const key = many ? 'desktopPicker.footer.sharedMany' : 'desktopPicker.footer.shared';
  return { tone: 'shared', text: t(key, { account }) };
}

/**
 * What the shell refused, in words, with the one way out where there is one: sharing the
 * shared folder around the chosen one, or letting the chosen one replace those inside it.
 */
export function footerProblem(
  found: AcceptProblem | null,
  context: ErrorContext,
  accept: (answer: PickerAnswer) => void,
  t: TFunction,
): FooterProblem | null {
  if (!found) return null;
  const { error, answer } = found;
  const text = pickerErrorText(error, context, t);
  const params = error.params ?? {};
  if (answer?.kind === 'host' && error.code === 'folder_inside_shared' && params.folder) {
    const outer = params.folder;
    const inner = params.path ?? answer.paths[0] ?? '';
    return {
      tone: 'warn',
      ...text,
      action: {
        label: t('desktopPicker.footer.shareOuter', { folder: context.nameOf(outer) }),
        onPress: () => accept(answerWithOuter(answer, inner, outer)),
      },
    };
  }
  if (answer?.kind === 'host' && error.code === 'folder_contains_shared') {
    return {
      tone: 'warn',
      ...text,
      action: {
        label: t('desktopPicker.footer.replace'),
        onPress: () => accept(answerReplacing(answer)),
      },
    };
  }
  return { tone: 'danger', ...text };
}
