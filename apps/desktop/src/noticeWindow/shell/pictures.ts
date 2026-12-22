import type { DeskNoticeSource } from '@/ipc/types';
import type { NoticeShell } from './shell';

/** Pictures the daemon made or checked, never an address. Only ever shown by an `<img>`. */
const PICTURE = /^data:image\/(png|jpeg|webp|svg\+xml)[;,]/;

/** Which picture a card's source has: the same version is asked for once. */
export interface PictureOf {
  key: string;
  load(shell: NoticeShell): Promise<{ dataUrl: string } | null>;
}

export function pictureOf({ member, account, plugin }: DeskNoticeSource): PictureOf | null {
  if (member) {
    const { card } = member;
    if (card?.avatar.kind !== 'image') return null;
    const { project, member: id, avatar } = card;
    return {
      key: `member:${project}:${id}:${avatar.version}`,
      load: (shell) => shell.call('crew.memberImage', { project, member: id }),
    };
  }
  if (account) {
    if (account.avatar === undefined) return null;
    return {
      key: `account:${account.id}:${account.avatar}`,
      load: (shell) => shell.call('instance.avatar', { instance: account.id }),
    };
  }
  if (!plugin) return null;
  return {
    key: `plugin:${plugin.id}`,
    load: (shell) => shell.call('plugin.icon', { plugin: plugin.id }),
  };
}

/** The pictures this page asked for so far; one that failed is asked for again next time. */
export class Pictures {
  private readonly shell: NoticeShell;
  private readonly loaded = new Map<string, string | null>();
  private readonly loading = new Map<string, Promise<string | null>>();

  constructor(shell: NoticeShell) {
    this.shell = shell;
  }

  /** Null until it is there, or without one. */
  now(key: string): string | null {
    return this.loaded.get(key) ?? null;
  }

  load({ key, load }: PictureOf): Promise<string | null> {
    const known = this.loaded.get(key);
    if (known !== undefined) return Promise.resolve(known);
    const running = this.loading.get(key);
    if (running) return running;
    const next = load(this.shell)
      .then((image) => {
        const picture = image && PICTURE.test(image.dataUrl) ? image.dataUrl : null;
        this.loaded.set(key, picture);
        return picture;
      })
      .catch(() => null)
      .finally(() => this.loading.delete(key));
    this.loading.set(key, next);
    return next;
  }
}
