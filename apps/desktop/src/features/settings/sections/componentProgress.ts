import type { TFunction } from 'i18next';
import type { ComponentState } from '@/ipc/types';
import type { Format } from '@/lib/useFormat';

export interface ComponentProgress {
  label: string;
  /** Percent of the whole install done; undefined while that can't be told. */
  value: number | undefined;
}

/**
 * Where unpacking starts on the one bar: downloading fills the bar up to here and unpacking the
 * rest, so the bar only ever moves forward between the two.
 */
const DOWNLOAD_SHARE = 90;

/** What an install is doing, for a progress bar; null when nothing is under way. */
export function componentProgress(
  state: ComponentState,
  format: Format,
  t: TFunction,
  /** What unpacking is called for this install, such as copying from an existing SDK. */
  extractingLabel?: string,
): ComponentProgress | null {
  switch (state.kind) {
    case 'resolving':
      return { label: t('settings.components.resolving'), value: undefined };
    case 'downloading':
      return {
        label:
          state.totalMib !== null
            ? t('settings.components.downloading', {
                done: format.mebibytes(state.receivedMib),
                total: format.mebibytes(state.totalMib),
              })
            : t('settings.components.downloaded', { done: format.mebibytes(state.receivedMib) }),
        value: state.percent === null ? undefined : (state.percent * DOWNLOAD_SHARE) / 100,
      };
    case 'extracting':
      return {
        label: extractingLabel ?? t('settings.components.extracting'),
        value:
          state.percent === null
            ? undefined
            : DOWNLOAD_SHARE + (state.percent * (100 - DOWNLOAD_SHARE)) / 100,
      };
    default:
      return null;
  }
}

/** Whether an install is under way and can be cancelled. */
export function isInstalling(state: ComponentState): boolean {
  return state.kind === 'resolving' || state.kind === 'downloading' || state.kind === 'extracting';
}
