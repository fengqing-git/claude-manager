import type { TFunction } from 'i18next';
import type { GuardItem, GuardItemKind, Notice } from '@/ipc/types';
import { baseName, tildePath } from '@/lib/paths';
import { isWindows } from '@/lib/platform';

export interface GuardText {
  title: string;
  description: string;
}

/** What the guard did, the same words for an item in the list and for its notice. */
function describe(
  kind: GuardItemKind,
  repo: string,
  details: string,
  account: string,
  t: TFunction,
): GuardText {
  const name = baseName(repo);
  const windows = isWindows();
  switch (kind) {
    case 'config':
      return {
        title: t('guard.config.title', { repo: name }),
        description: t(windows ? 'guard.config.windows.description' : 'guard.config.description', {
          account,
          keys: details,
        }),
      };
    case 'hook':
      return {
        title: t('guard.hook.title', { repo: name }),
        description: t(windows ? 'guard.hook.windows.description' : 'guard.hook.description', {
          account,
          hooks: details,
        }),
      };
    case 'link':
      return {
        title: t('guard.link.title', { repo: name }),
        description: t(windows ? 'guard.link.windows.description' : 'guard.link.description', {
          target: tildePath(details),
        }),
      };
  }
}

export function guardItemText(item: GuardItem, t: TFunction, list: (items: string[]) => string) {
  const details = item.kind === 'link' ? (item.details[0] ?? '') : list(item.details);
  return describe(item.kind, item.repo, details, list(item.accounts), t);
}

/** One short line for the guard's list: who added what, or where a link pointed. */
export function guardItemDetail(
  item: GuardItem,
  t: TFunction,
  list: (items: string[]) => string,
): string {
  const account = list(item.accounts);
  switch (item.kind) {
    case 'config':
      return t('guard.detail.config', { account, keys: list(item.details) });
    case 'hook':
      return t('guard.detail.hook', { account, hooks: list(item.details) });
    case 'link':
      return t('guard.detail.link', { target: tildePath(item.details[0] ?? '') });
  }
}

const NOTICE_KINDS: Partial<Record<Notice['code'], GuardItemKind>> = {
  git_config_reverted: 'config',
  git_hook_quarantined: 'hook',
  git_link_quarantined: 'link',
};

/** The words for a guard notice; null for notices that aren't the guard's. */
export function guardNoticeText(
  notice: Notice,
  t: TFunction,
): (GuardText & { id?: string; reveal?: string }) | null {
  const params = notice.params ?? {};
  const repo = params.repo ?? params.folder ?? '';
  const kind = NOTICE_KINDS[notice.code];
  if (kind) {
    const details =
      kind === 'config' ? params.keys : kind === 'hook' ? params.hooks : params.target;
    return { ...describe(kind, repo, details ?? '', params.account ?? '', t), id: params.id };
  }
  if (notice.code === 'git_guard_failed') {
    const { detail } = params;
    const path = tildePath(params.path ?? repo);
    return {
      title: t('guard.failed.title', { repo: baseName(repo) }),
      description: detail
        ? t('guard.failed.descriptionWithDetail', { path, detail })
        : t('guard.failed.description', { path }),
      reveal: params.path ?? repo,
    };
  }
  if (notice.code === 'git_guard_throttled') {
    return {
      title: t('guard.throttled.title', { count: Number(params.count ?? 0) }),
      description: t(
        isWindows() ? 'guard.throttled.windows.description' : 'guard.throttled.description',
      ),
    };
  }
  return null;
}
