import type { TFunction } from 'i18next';
import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { showToast, type ToastMessage } from '@/ui/Toast';
import { type CloseOutcome, onCloseOutcome } from './worktreeClose';

/** What became of a closed tab's worktree, as a notification says it. */
export function outcomeToast({ kind, name, reason }: CloseOutcome, t: TFunction): ToastMessage {
  if (kind === 'removed') {
    return { title: t('chat.worktree.toast.removed', { name }), tone: 'success' };
  }
  if (kind === 'kept') return { title: t('chat.worktree.toast.kept', { name }) };
  // The worktree is as it was, and the list can still remove it: a warning, not an error.
  if (reason === 'busy' || reason === 'locked' || reason === 'dirty') {
    return { title: t(`chat.worktree.toast.${reason}`, { name }), tone: 'warn' };
  }
  return { title: t('chat.worktree.toast.failed', { name }), tone: 'error' };
}

/** Tells what became of the worktree of each tab closed in this window. */
export function useWorktreeToasts(): void {
  const { t } = useTranslation();
  useEffect(() => onCloseOutcome((outcome) => void showToast(outcomeToast(outcome, t))), [t]);
}
