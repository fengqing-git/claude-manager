import { isWithin } from '@/lib/paths';
import { hostAncestors, isSamePath } from '../picker/pickerPaths';
import type {
  HostListing,
  LinuxListing,
  PickerAnswer,
  PickerHost,
  Places,
  Sharing,
} from '../picker/pickerWire';
import type { Platform } from '../protocol';

// The folder picker's shell for the harness: made-up folders of a Mac or a Windows PC, a few
// shared ones, a Linux tree, and folders that list slowly, fail, or answer with the errors the
// picker has to resolve.

type Tree = { [name: string]: Tree };

interface Shared {
  path: string;
  readOnly: boolean;
  available: boolean;
}

const MANY = Object.fromEntries(
  Array.from({ length: 180 }, (_, index) => [`資料夾 ${String(index + 1).padStart(3, '0')}`, {}]),
);

function hostTree(): Tree {
  return {
    Desktop: { 截圖: {}, 待整理: {} },
    Documents: {
      報告: { '2025': {}, '2026': {} },
      設計稿: { 首頁: {}, 圖示: {} },
      團隊: { 週報: {}, 會議紀錄: {} },
      '稅務 2026': {},
    },
    Downloads: { 安裝檔: {} },
    Developer: {
      'claude-manager': { apps: { desktop: {} }, crates: {}, docs: {}, '.git': {} },
      website: { src: {}, public: {} },
      實驗: {},
      很多資料夾: MANY,
      慢慢載入: { 終於出現了: {} },
      沒有權限: {},
      空資料夾: {},
    },
    Movies: {},
    Music: {},
    Pictures: { 旅行: { 京都: {}, 花蓮: {} } },
    Public: {},
    '.config': { gh: {} },
    '.ssh': {},
  };
}

const LINUX_TREE: Tree = {
  bin: {},
  etc: { apt: {} },
  home: {
    ann: {
      projects: { demo: {}, notes: {}, 'very-long-project-name-for-testing-ellipsis': {} },
      Downloads: {},
      卡住的資料夾: {},
      '.cache': {},
      '.config': {},
    },
  },
  opt: {},
  tmp: {},
  usr: { local: {}, share: {} },
  var: {},
};

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

function apiError(code: string, message: string, params?: Record<string, string>) {
  return params ? { code, message, params } : { code, message };
}

export interface FakePickerEvents {
  /** The answer went through: Linux has its folders and the picker closes. */
  closed(request: number): void;
  note(what: string): void;
}

export class FakePickerHost implements PickerHost {
  private readonly home: string;
  private readonly tree: Tree;
  private readonly shared: Shared[];
  /** Shared with other accounts only: choosing inside it asks to share it instead. */
  private readonly team: string;
  private readonly separator: string;

  constructor(
    private readonly platform: Platform,
    private readonly events: FakePickerEvents,
  ) {
    this.separator = platform === 'windows' ? '\\' : '/';
    this.home = platform === 'windows' ? 'C:\\Users\\ann' : '/Users/ann';
    this.tree = hostTree();
    this.shared = [
      {
        path: this.join(this.home, 'Developer', 'claude-manager'),
        readOnly: false,
        available: true,
      },
      { path: this.join(this.home, 'Documents', '設計稿'), readOnly: true, available: true },
      {
        path: platform === 'windows' ? 'E:\\Archive' : '/Volumes/Backup/Archive',
        readOnly: false,
        available: false,
      },
    ];
    this.team = this.join(this.home, 'Documents', '團隊');
  }

  async places(request: number): Promise<Places> {
    this.events.note(`desktop_picker_places ${request}`);
    await wait(120);
    const windows = this.platform === 'windows';
    return {
      account: 'Work',
      start: null,
      computer: [
        { kind: 'home', name: 'ann', path: this.home },
        { kind: 'desktop', name: 'Desktop', path: this.join(this.home, 'Desktop') },
        { kind: 'documents', name: 'Documents', path: this.join(this.home, 'Documents') },
        { kind: 'downloads', name: 'Downloads', path: this.join(this.home, 'Downloads') },
        windows
          ? { kind: 'volume', name: '資料 (D:)', path: 'D:\\' }
          : { kind: 'volume', name: 'Photos', path: '/Volumes/Photos' },
      ],
      shared: this.shared.map(({ path, readOnly, available }) => ({
        name: path.split(/[\\/]/).at(-1) ?? path,
        path,
        readOnly,
        available,
      })),
      linuxHome: '/home/ann',
    };
  }

  async list(request: number, path: string): Promise<HostListing> {
    this.events.note(`desktop_picker_list ${request}`);
    const name = path.split(/[\\/]/).at(-1);
    await wait(name === '慢慢載入' ? 2500 : 90);
    if (name === '沒有權限') throw apiError('folder_access_denied', 'the folder cannot be read');
    const folder = this.find(path);
    if (!folder) throw apiError('folder_missing', 'no such folder');
    const ancestors = hostAncestors(path);
    const entries = Object.keys(folder)
      .sort((a, b) => a.localeCompare(b))
      .map((entry) => {
        const child = this.join(path, entry);
        return {
          name: entry,
          path: child,
          sharing: this.sharing(child),
          hidden: entry.startsWith('.'),
        };
      });
    return {
      path,
      parent: ancestors.at(-2) ?? null,
      sharing: this.sharing(path),
      entries: name === '很多資料夾' ? entries.slice(0, 120) : entries,
      truncated: name === '很多資料夾',
    };
  }

  async linuxList(request: number, path: string): Promise<LinuxListing> {
    this.events.note(`desktop_picker_linux_list ${request}`);
    await wait(path.endsWith('卡住的資料夾') ? 1800 : 110);
    if (path.endsWith('卡住的資料夾')) {
      throw apiError('guest_unreachable', 'Linux did not list the folder in time');
    }
    let folder: Tree | undefined = LINUX_TREE;
    for (const segment of path.split('/').filter(Boolean)) folder = folder?.[segment];
    if (!folder) throw apiError('folder_missing', 'no such folder');
    const parent = path === '/' ? null : path.slice(0, path.lastIndexOf('/')) || '/';
    return {
      path,
      parent,
      entries: Object.keys(folder).sort((a, b) => a.localeCompare(b)),
      truncated: false,
    };
  }

  async makeFolder(request: number, parent: string, name: string): Promise<string> {
    this.events.note(`desktop_picker_make_folder ${request}`);
    await wait(150);
    const folder = this.find(parent);
    if (!folder) throw apiError('folder_missing', 'no such folder');
    if (Object.keys(folder).some((known) => known.toLowerCase() === name.toLowerCase())) {
      throw apiError('name_taken', 'a folder with that name exists');
    }
    folder[name] = {};
    return this.join(parent, name);
  }

  async browse(request: number): Promise<string | null> {
    this.events.note(`desktop_picker_browse ${request}`);
    await wait(700);
    return this.join(this.home, 'Pictures', '旅行');
  }

  async answer(request: number, answer: PickerAnswer): Promise<void> {
    this.events.note(`desktop_picker_answer ${request} ${JSON.stringify(answer)}`);
    await wait(answer.kind === 'cancel' ? 20 : 650);
    if (answer.kind === 'host') {
      for (const path of answer.paths) {
        if (this.sharing(path) === 'shared') continue;
        if (!answer.share) throw apiError('folder_not_shared', 'not shared', { path });
        if (isWithin(path, this.team) && !isSamePath(path, this.team)) {
          throw apiError('folder_inside_shared', 'inside a shared folder', {
            path,
            folder: this.team,
            accounts: 'Lucky',
          });
        }
        const inside = this.shared.filter((shared) => isWithin(shared.path, path));
        if (inside.length > 0 && !answer.replace) {
          throw apiError('folder_contains_shared', 'contains shared folders', {
            path,
            folders: inside.map((shared) => shared.path).join(', '),
            count: String(inside.length),
          });
        }
      }
      for (const path of answer.paths) {
        if (this.sharing(path) === 'none') {
          this.shared.splice(
            0,
            this.shared.length,
            ...this.shared.filter((s) => !isWithin(s.path, path)),
          );
          this.shared.push({ path, readOnly: false, available: true });
        }
      }
    }
    setTimeout(() => this.events.closed(request), 30);
  }

  private sharing(path: string): Sharing {
    return this.shared.some((shared) => shared.available && isWithin(path, shared.path))
      ? 'shared'
      : 'none';
  }

  private join(...parts: string[]): string {
    return parts.reduce((path, part) =>
      path.endsWith(this.separator) ? `${path}${part}` : `${path}${this.separator}${part}`,
    );
  }

  /** The made-up folder at `path`: the home folder's tree, or a few folders around it. */
  private find(path: string): Tree | undefined {
    if (isWithin(path, this.home)) {
      let folder: Tree | undefined = this.tree;
      const rest = path.slice(this.home.length).split(/[\\/]/).filter(Boolean);
      for (const segment of rest) folder = folder?.[segment];
      return folder;
    }
    const around: Record<string, Tree> =
      this.platform === 'windows'
        ? {
            'c:\\': { Users: {}, 'Program Files': {}, Windows: {} },
            'c:\\users': { ann: {}, Public: {} },
            'd:\\': { 相片: {}, 備份: {} },
          }
        : {
            '/': { Applications: {}, Library: {}, Users: {}, Volumes: {} },
            '/users': { ann: {}, Shared: {} },
            '/volumes': { Photos: {}, Backup: {} },
            '/volumes/photos': { '2024': {}, '2025': {} },
          };
    return around[path.toLowerCase()];
  }
}
