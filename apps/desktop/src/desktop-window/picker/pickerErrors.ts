import type { TFunction } from 'i18next';
import { describeError, type ErrorText, hasCatalogEntry } from '@/i18n/errorText';
import type { ApiError, ErrorCode, Language } from '@/ipc/types';

/** What the shell rejected with, as an `ApiError`; anything else is one the picker cannot read. */
export function asApiError(error: unknown): ApiError {
  if (typeof error === 'object' && error !== null) {
    const { code, message, params } = error as Partial<ApiError>;
    if (typeof code === 'string' && typeof message === 'string') {
      const isParams =
        typeof params === 'object' &&
        params !== null &&
        Object.values(params).every((value) => typeof value === 'string');
      const known = code as ErrorCode;
      return isParams ? { code: known, message, params } : { code: known, message };
    }
  }
  return { code: 'internal', message: error instanceof Error ? error.message : String(error) };
}

export interface ErrorContext {
  language: Language;
  /** The account's name, which some texts speak of. */
  account: string;
  /** A folder's name as the picker shows it, for the paths the shell's errors carry. */
  nameOf(path: string): string;
  /** The folder the failed call was about, when the error does not say. */
  folder?: string;
  /** The name the person typed, for a folder that could not be made. */
  name?: string;
}

/**
 * The shared error texts (cm-proto's catalog, as the rest of the app shows them), with folders
 * named the picker's way instead of by their paths; a code the catalog lacks gets a general
 * line rather than the shell's English.
 */
export function pickerErrorText(error: ApiError, context: ErrorContext, t: TFunction): ErrorText {
  if (!hasCatalogEntry(error.code, context.language)) {
    return { title: t('desktopPicker.errors.title'), hint: t('desktopPicker.errors.hint') };
  }
  const given = error.params ?? {};
  const params: Record<string, string> = { account: context.account, ...given };
  const path = given.path ?? context.folder;
  if (path !== undefined) params.path = context.nameOf(path);
  if (given.folder !== undefined) params.folder = context.nameOf(given.folder);
  if (given.folders !== undefined) {
    params.folders = given.folders.split(', ').map(context.nameOf).join(', ');
  }
  if (context.name !== undefined && given.name === undefined) params.name = context.name;
  return describeError({ ...error, params }, context.language);
}
