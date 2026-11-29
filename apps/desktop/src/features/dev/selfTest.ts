import { error as logError, info as logInfo } from '@tauri-apps/plugin-log';
import type { Connection } from '@/ipc/client';
import { runTerminalSelfTest } from './terminalSelfTest';

declare global {
  interface Window {
    /** Set by the desktop shell when started with `CM_SELF_TEST` (never in the installed app). */
    __CM_SELF_TEST__?: string;
  }
}

/** Waits for the first connection to the background service. */
function connected(connection: Connection): Promise<void> {
  const { client } = connection;
  if (client.connectionState() === 'connected') return Promise.resolve();
  return new Promise((resolve) => {
    const stop = client.onConnectionChange((state) => {
      if (state !== 'connected') return;
      stop();
      resolve();
    });
  });
}

/**
 * Runs the self-test the shell asked for, writes its results to gui.log, and quits; does
 * nothing when none was asked for. The installed app never asks.
 */
export async function runRequestedSelfTest(connection: Connection): Promise<void> {
  const name = window.__CM_SELF_TEST__;
  if (name !== 'terminal') return;
  try {
    await connected(connection);
    const lines = await runTerminalSelfTest(connection);
    for (const line of lines) await logInfo(`self-test ${name}: ${line}`);
  } catch (error) {
    await logError(`self-test ${name} failed: ${error instanceof Error ? error.message : error}`);
  } finally {
    await connection.host.quit({ stopAll: false });
  }
}
