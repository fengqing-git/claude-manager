import { describe, expect, it } from 'vitest';
import { resources } from './resources';

type Tree = { [key: string]: string | Tree };

function flatten(tree: Tree, prefix = '', entries = new Map<string, string>()) {
  for (const [key, value] of Object.entries(tree)) {
    const path = prefix ? `${prefix}.${key}` : key;
    if (typeof value === 'string') entries.set(path, value);
    else flatten(value, path, entries);
  }
  return entries;
}

/** Words and key symbols that only make sense on a Mac. */
const MAC_TERMS = [
  /\bMac\b/,
  /macOS/,
  /Apple/,
  /Finder/,
  /keychain/i,
  /鑰匙圈/,
  /VoiceOver/,
  /\bDock\b/,
  /menu bar/i,
  /選單列/,
  /Terminal\.app/,
  /login shell/i,
  /登入 shell/,
  /~\/Library/,
  /\.app\b/,
  /[⌘⌥⌃⇧]/,
  /Apple Silicon/,
  /System Settings/,
  /系統設定/,
  /Control-click/,
  /Control-點按/,
  /trackpad/i,
  /軌跡板/,
  /\bReturn\b/,
  /钥匙串/,
  /菜单栏/,
  /登录 shell/,
  /系统设置/,
  /触控板/,
  /キーチェーン/,
  /メニューバー/,
  /ログインシェル/,
  /システム設定/,
  /トラックパッド/,
];

/** Mac texts that never show on Windows, so they need no Windows variant. */
const MAC_ONLY: Readonly<Record<string, string>> = {
  'settings.appearance.screenReaderVoiceOver':
    'Shown only while VoiceOver runs, which the shell reports on macOS alone.',
  ...Object.fromEntries(
    ['settings.general.hideDockIcon', 'settings.general.hideDockIconDescription'].map((key) => [
      key,
      'GeneralSettings shows it on macOS alone: Windows hides the taskbar button with the window.',
    ]),
  ),
  'folders.openSettings': 'FolderRow offers File Explorer instead of System Settings on Windows.',
  'folders.states.refused': 'Windows folders have one state for every refusal: inaccessible.',
  'folders.problem.refused': 'Windows folders have one state for every refusal: inaccessible.',
  'folders.problem.noPermissionHint':
    'Windows folders have one state for every refusal, with its own File Explorer text.',
  'folders.problem.unreachable.refused':
    'Windows folders have one state for every refusal: inaccessible.',
  'folders.problem.unreachable.noPermission':
    'Windows folders have one state for every refusal, with its own File Explorer text.',
  'folders.errors.refused.title': 'Shown only on macOS; Windows keeps the catalog’s own text.',
  'folders.errors.refused.hint': 'Shown only on macOS; Windows keeps the catalog’s own text.',
  'folders.errors.noPermission.hint': 'Shown only on macOS; Windows keeps the catalog’s own text.',
  'dev.folderRefused': 'A mock scenario of macOS refusing the background service a folder.',
  'dev.folderAllowed': 'A mock scenario of macOS refusing the background service a folder.',
  'accountSettings.hardware.hostCpu':
    'Shown only for aarch64 Linux, which runs on Apple Silicon Macs alone.',
  'mcp.host.checkProblem.timedOut.title':
    'HostControlGroup shows the permission checks on macOS alone.',
  'mcp.host.checkProblem.timedOut.hint':
    'HostControlGroup shows the permission checks on macOS alone.',
  'errorAction.revealApp':
    'Offered only for update_location_read_only and app_move_failed, which the macOS shell alone reports.',
  'errorReason.desktopHelperLeft.hint':
    'Only the Mac’s per-account 桌面版 helper app can go away without closing; Windows has none.',
  'disks.thisMac': 'A path on Windows always names its drive.',
  ...Object.fromEntries(
    [
      'disks.missing.openSettings',
      'disks.missing.refused.status',
      'disks.missing.refused.title',
      'disks.refusal.refused',
    ].map((key) => [key, 'Only macOS asks before a program may use a disk.']),
  ),
  'crewLineup.quota.qoder':
    'QuotaLines shows it on macOS alone: Windows opens browser cookies with DPAPI and never asks.',
  'feedback.attachments.items.systemFiles':
    'Only a Mac gathers system-files.json; Windows has no machine-wide limit of open files.',
  ...Object.fromEntries(
    [
      'authGate.keychain.title',
      'authGate.keychain.body',
      'authGate.keychain.banner',
      'dev.keychainPrompt',
    ].map((key) => [
      key,
      'Only the macOS shell reports waitingForKeychain; the mock offers it off Windows alone.',
    ]),
  ),
  ...Object.fromEntries(
    ['translocated', 'reopenNote', 'manual', 'manualOnly', 'reveal', 'unreachableHint'].map(
      (key) => [
        `launchBlocked.${key}`,
        'The launch gate refuses only Mac apps outside the Applications folder.',
      ],
    ),
  ),
};

/** Texts about which of the two systems a computer runs: they name both, so they suit both. */
const NAMES_BOTH = ['monitoring.versions', 'monitoring.desktopOnly.versions'];

const languages = Object.fromEntries(
  Object.entries(resources).map(([language, { translation }]) => [
    language,
    flatten(translation as unknown as Tree),
  ]),
) as Record<keyof typeof resources, Map<string, string>>;
const zhTW = languages['zh-TW'];

const isWindowsKey = (key: string) => key.split('.').includes('windows');
const macTerm = (text: string) => MAC_TERMS.find((term) => term.test(text));
const isMacSpecific = (key: string) =>
  Object.values(languages).some((texts) => macTerm(texts.get(key) ?? '') !== undefined);

/** `settings.general.menuBar` → `settings.general.windows.menuBar`, as the sections do. */
function windowsVariant(key: string): string {
  const parts = key.split('.');
  parts.splice(-1, 0, 'windows');
  return parts.join('.');
}

describe('Windows texts', () => {
  it('exist for every Mac-specific text that Windows can show', () => {
    const missing = [...zhTW.keys()].filter(
      (key) =>
        !isWindowsKey(key) &&
        !(key in MAC_ONLY) &&
        !NAMES_BOTH.includes(key) &&
        isMacSpecific(key) &&
        !zhTW.has(windowsVariant(key)),
    );
    expect(missing).toEqual([]);
  });

  it('are not needed by a text that names both systems in every language', () => {
    for (const [language, texts] of Object.entries(languages)) {
      for (const key of NAMES_BOTH) {
        expect(texts.get(key), `${language} ${key}`).toMatch(/macOS.*Windows/);
      }
    }
  });

  it('never mention Mac things', () => {
    for (const [language, texts] of Object.entries(languages)) {
      for (const [key, text] of texts) {
        if (isWindowsKey(key)) expect(macTerm(text), `${language} ${key}`).toBeUndefined();
      }
    }
  });

  it('stand in for a text that exists', () => {
    for (const key of zhTW.keys()) {
      if (!isWindowsKey(key)) continue;
      const counterpart = key
        .split('.')
        .filter((part) => part !== 'windows')
        .join('.');
      expect(zhTW.has(counterpart), key).toBe(true);
    }
  });

  it('leave out only texts that are still Mac-specific and have no variant', () => {
    for (const key of Object.keys(MAC_ONLY)) {
      expect(zhTW.has(key), key).toBe(true);
      expect(isMacSpecific(key), key).toBe(true);
      expect(zhTW.has(windowsVariant(key)), key).toBe(false);
    }
  });
});
