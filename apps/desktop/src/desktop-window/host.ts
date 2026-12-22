import { Channel, invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type { FrameTiming } from './frameClock';
import type { InputHost } from './outbox';
import {
  type PickerAnswer,
  type PickerHost,
  parseBrowsed,
  parseHostListing,
  parseLinuxListing,
  parseMadeFolder,
  parsePlaces,
} from './picker/pickerWire';
import { type Attached, type InputMessage, parseAttached, type WindowCommand } from './protocol';
import { detectSharedFrames, SharedFrames } from './sharedFrames';
import type { SoundHost } from './sound/windowSound';

/** What the page needs from the shell; the harness stands in for it in a browser. */
export interface DesktopHost extends InputHost {
  /** Starts the window's stream; `onMessage` gets JSON messages and frame buffers. */
  attach(onMessage: (message: unknown) => void): Promise<Attached>;
  /** The page took in the frame; `timing` feeds the shell's smoothness statistics. */
  frameDone(id: number, serial: number, timing?: FrameTiming): Promise<void>;
  /** The native window's title, which names the canvas for assistive technology. */
  title(): Promise<string | null>;
  /** The folder picker's calls, while the shell has one open in this window. */
  readonly picker: PickerHost;
  /** 「斷開」: ends the session someone else operates this computer in. */
  endSession(grant: string): Promise<void>;
  /** The app's sound, on a channel of its own, so frames never wait behind it. */
  readonly sound: SoundHost;
}

export function createTauriHost(): DesktopHost {
  return {
    async attach(onMessage) {
      const environment = detectSharedFrames();
      const shared = environment ? new SharedFrames(environment) : null;
      const channel = new Channel<unknown>(shared ? shared.wrap(onMessage) : onMessage);
      // Listening before the shell hears of the channel, so no buffer can come first.
      shared?.listen(channel.id);
      try {
        const answer = parseAttached(
          await invoke<unknown>('desktop_window_attach', {
            channel,
            sharedBuffers: shared !== null,
          }),
        );
        if (!answer) throw new Error('desktop_window_attach answered with something unknown');
        return answer;
      } catch (error) {
        shared?.close();
        throw error;
      }
    },
    frameDone: (id, serial, timing) =>
      invoke('desktop_frame_done', {
        id,
        serial,
        work: timing?.work,
        paint: timing?.paint,
        paintSerial: timing?.paintSerial,
      }),
    input: (events: InputMessage[]) => invoke('desktop_input', { events }),
    paste: (isPlain) => invoke('desktop_paste', { plain: isPlain }),
    windowCommand: (command: WindowCommand) => invoke('desktop_window_command', { command }),
    title: () =>
      getCurrentWindow()
        .title()
        .catch(() => null),
    picker: createTauriPicker(),
    endSession: (grant) => invoke('desktop_end_grant', { grant }),
    sound: {
      attach: async (onSound) => {
        await invoke('desktop_sound_attach', { channel: new Channel<unknown>(onSound) });
      },
      report: (position, delayMs) => invoke('desktop_sound_report', { position, delayMs }),
      mute: (isMuted) => invoke('desktop_sound_mute', { muted: isMuted }),
    },
  };
}

/** Calls `command` and checks its answer; one the page does not understand is an error. */
async function call<T>(
  command: string,
  args: Record<string, unknown>,
  parse: (value: unknown) => T | undefined,
): Promise<T> {
  const parsed = parse(await invoke<unknown>(command, args));
  if (parsed === undefined) {
    throw { code: 'internal', message: `${command} answered with something unknown` };
  }
  return parsed;
}

const orUndefined =
  <T>(parse: (value: unknown) => T | null) =>
  (value: unknown) =>
    parse(value) ?? undefined;

function createTauriPicker(): PickerHost {
  return {
    places: (request) => call('desktop_picker_places', { request }, orUndefined(parsePlaces)),
    list: (request, path) =>
      call('desktop_picker_list', { request, path }, orUndefined(parseHostListing)),
    linuxList: (request, path) =>
      call('desktop_picker_linux_list', { request, path }, orUndefined(parseLinuxListing)),
    makeFolder: (request, parent, name) =>
      call('desktop_picker_make_folder', { request, parent, name }, orUndefined(parseMadeFolder)),
    browse: (request) => call('desktop_picker_browse', { request }, parseBrowsed),
    answer: async (request: number, answer: PickerAnswer) => {
      await invoke('desktop_picker_answer', { request, answer });
    },
  };
}

/** Whether a Channel message is a frame; works for buffers from any JavaScript realm. */
export function isFrameBuffer(message: unknown): message is ArrayBuffer {
  return Object.prototype.toString.call(message) === '[object ArrayBuffer]';
}
