import { getCurrentWindow } from '@tauri-apps/api/window';
import type { WindowFrameHost } from '../client';

/**
 * The current window through Tauri's window API (`core:window` permissions), looked up when
 * first used, once the shell has said which window this is.
 */
export function createWindowFrame(): WindowFrameHost {
  return {
    minimize: () => getCurrentWindow().minimize(),
    toggleMaximize: () => getCurrentWindow().toggleMaximize(),
    close: () => getCurrentWindow().close(),
    onMaximizedChange(listener) {
      const window = getCurrentWindow();
      let isActive = true;
      let last: boolean | null = null;
      const check = () =>
        void window.isMaximized().then(
          (isMaximized) => {
            if (!isActive || isMaximized === last) return;
            last = isMaximized;
            listener(isMaximized);
          },
          () => {},
        );
      // Maximizing, restoring, and snapping all resize the window.
      const stop = window.onResized(check);
      check();
      return () => {
        isActive = false;
        void stop.then((unlisten) => unlisten());
      };
    },
  };
}
