import type { TerminalHandlers, TerminalSession } from '../client';

/**
 * The streams the window has open that the background service does not hold, so a simulated
 * relaunch ends them the way the shell does when the window goes.
 */
export class AppStreams {
  private readonly open = new Set<TerminalSession>();

  /** Opens a stream through `start`, kept here until it ends or is closed. */
  track(start: (handlers: TerminalHandlers) => TerminalSession, handlers: TerminalHandlers) {
    let session: TerminalSession | null = null;
    const forget = () => {
      if (session) this.open.delete(session);
    };
    const opened = start({
      onEvent: (event) => {
        if ('exit' in event || 'error' in event) forget();
        handlers.onEvent(event);
      },
      onData: (data) => handlers.onData(data),
    });
    session = {
      ...opened,
      write: (data) => opened.write(data),
      pasteImage: (png, isCurrent) => opened.pasteImage(png, isCurrent),
      captureClipboardImage: () => opened.captureClipboardImage(),
      resize: (cols, rows) => opened.resize(cols, rows),
      ack: (bytes) => opened.ack(bytes),
      close: () => {
        forget();
        opened.close();
      },
    };
    this.open.add(session);
    return session;
  }

  /** Ends every stream the window had: their programs end with them. */
  closeAll(): void {
    for (const session of [...this.open]) session.close();
  }
}
