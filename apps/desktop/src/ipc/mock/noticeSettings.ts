// The notice window's settings as the background service starts them (`Preferences.notices` in
// cm-model), and quiet time. The window itself is the desktop shell's: a browser never lists or
// dismisses a notice.
import type { Methods } from '../methods';
import type { NoticePreferences } from '../types';
import type { MockRuntime } from './runtime';

const HOUR_MS = 60 * 60 * 1000;
/** When `morning` begins, by this computer's clock. */
const MORNING_HOUR = 8;

export function defaultNotices(): NoticePreferences {
  return {
    isOn: true,
    needsYou: true,
    finished: true,
    failed: true,
    computer: true,
    plugins: true,
    showsContent: true,
    sound: false,
    quietUntil: null,
  };
}

/** The next eight in the morning. */
function morningAfter(now: number): number {
  const morning = new Date(now);
  morning.setHours(MORNING_HOUR, 0, 0, 0);
  if (morning.getTime() <= now) morning.setDate(morning.getDate() + 1);
  return morning.getTime();
}

export function noticeHandlers(runtime: MockRuntime) {
  const { state } = runtime;
  return {
    'deskNotice.setQuiet': ({ until }: Methods['deskNotice.setQuiet']['params']) => {
      const now = runtime.now();
      const end = until === 'hour' ? now + HOUR_MS : until === 'morning' ? morningAfter(now) : null;
      state.preferences = {
        ...state.preferences,
        notices: {
          ...state.preferences.notices,
          quietUntil: end === null ? null : new Date(end).toISOString(),
        },
      };
      runtime.emit({ event: 'prefs.changed', data: structuredClone(state.preferences) });
      return structuredClone(state.preferences);
    },
    'deskNotice.setSight': () => null,
  };
}
