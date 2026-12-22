import type { NoticePlace } from '@/ipc/client';
import type { MethodName, ParamsOf, ResultOf } from '@/ipc/methods';
import type { DeskNotices } from '@/ipc/types';

// What the window and the shell say to each other (docs/desktop.md, 〈通知小窗〉). The page has
// these five commands and nothing else of the app.

export interface NoticeLook {
  /** `zh-TW`, `zh-CN`, `ja` or `en`. */
  language: string;
  /** Null follows the system. */
  theme: 'light' | 'dark' | null;
}

export type ShellMessage =
  | {
      /** Everything at once: the first message, and again after every reconnect. */
      kind: 'state';
      look: NoticeLook;
      connected: boolean;
      isOperated: boolean;
      isShown: boolean;
      notices: DeskNotices;
    }
  | { kind: 'look'; look: NoticeLook }
  | { kind: 'notices'; notices: DeskNotices }
  /** The window came on screen or changed places, or was put away with its countdowns. */
  | { kind: 'screen'; isShown: boolean }
  /** Whether the pointer is over a card, right even while another app has the keyboard. */
  | { kind: 'pointer'; isInside: boolean }
  | { kind: 'keyboard'; hasIt: boolean }
  | { kind: 'connection'; connected: boolean }
  /** Someone else operates this computer: a yes is given in the app then. */
  | { kind: 'operated'; isOperated: boolean };

/** Where something is drawn, in CSS pixels from the page's top left: clicks elsewhere pass on. */
export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface NoticeShell {
  /** Starts hearing the shell; the first message is `state`. */
  start(listener: (message: ShellMessage) => void): () => void;
  /** What is drawn now; nothing at all puts the window away. */
  layout(cards: readonly Box[]): void;
  /** Asks for the keyboard, or gives it back to the app that had it. */
  keyboard(wanted: boolean): void;
  /** Brings the app to the front, there. */
  open(place: NoticePlace): Promise<void>;
  /** A daemon call; the shell lets through only what a notice in the list is answered with. */
  call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>>;
}
