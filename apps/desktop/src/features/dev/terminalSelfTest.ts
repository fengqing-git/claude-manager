import {
  connectTerminal,
  disposeTerminal,
  inputTerminal,
  mountTerminal,
} from '@/features/terminal/terminalRegistry';
import { FONT_SIZE, terminalTheme } from '@/features/terminal/theme';
import type { Connection } from '@/ipc/client';
import { TerminalProbe } from './terminalProbe';

// Measures terminal output the way a person sees it: the shell runs in a real session of the
// first account, input goes in through the terminal like typing, and a run ends when the
// terminal has parsed a marker printed after the command. The window stays hidden, so this
// measures everything but painting.

const MARKER = 'cm-selftest-mark';
/** Prints the marker without the typed command line containing it. */
const PRINT_MARKER = "printf 'cm-%s\\n' selftest-mark";
const SHELL_START_TIMEOUT = 30_000;
const RUN_TIMEOUT = 90_000;
/** Long enough for output to fill every buffer between the program and the terminal. */
const FLOOD_BEFORE_INTERRUPT = 1500;

const FLOODS = [
  // macOS `head` writes each line by itself to a terminal: a slow program, not a slow app.
  'yes | head -c 20000000',
  // The same lines in large writes, so the app is what limits the rate.
  'yes | head -c 100000000 | cat',
];
const INTERRUPTS = ['yes', 'yes | cat'];

interface Shell {
  tabId: string;
  probe: TerminalProbe;
  close(): void;
}

let shells = 0;

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

function megabytes(bytes: number): string {
  return `${(bytes / 1e6).toFixed(1)} MB`;
}

async function openShell(connection: Connection, instance: string, cwd: string): Promise<Shell> {
  shells += 1;
  const tabId = `self-test-${shells}`;
  const container = document.createElement('div');
  Object.assign(container.style, {
    position: 'fixed',
    left: '0',
    top: '0',
    width: '960px',
    height: '600px',
    visibility: 'hidden',
    pointerEvents: 'none',
  });
  document.body.append(container);
  const probe = new TerminalProbe(MARKER);
  mountTerminal(tabId, container, {
    fontSize: FONT_SIZE.default,
    theme: terminalTheme('light', 'light'),
    screenReader: false,
  });
  connectTerminal(
    tabId,
    {
      client: probe.wrap(connection.client),
      instance,
      appVersion: connection.host.appVersion,
      openLink: () => {},
      copyText: () => {},
      copyFromLinux: () => {},
    },
    { kind: 'shell', cwd },
  );
  const close = () => {
    disposeTerminal(tabId);
    container.remove();
  };
  try {
    // The shell is ready once it has run a command.
    probe.arm();
    inputTerminal(tabId, `${PRINT_MARKER}\r`);
    await probe.markerParsed(SHELL_START_TIMEOUT);
  } catch (error) {
    close();
    throw error;
  }
  return { tabId, probe, close };
}

function describeLag(probe: TerminalProbe): string {
  const { average, max } = probe.lag;
  return `output waited ${Math.round(average)} ms on average (at most ${Math.round(max)} ms) to be parsed`;
}

async function flood(shell: Shell, command: string): Promise<string> {
  const { probe, tabId } = shell;
  probe.arm();
  const before = probe.parsed;
  const chunksBefore = probe.chunks;
  const receivedBefore = probe.received;
  const started = performance.now();
  inputTerminal(tabId, `${command}; ${PRINT_MARKER}\r`);
  let parsedAt: number;
  try {
    parsedAt = await probe.markerParsed(RUN_TIMEOUT);
  } catch {
    const seconds = (performance.now() - started) / 1000;
    const parsed = probe.parsed - before;
    return (
      `"${command}" did not finish in ${seconds.toFixed(0)} s: ${megabytes(parsed)} parsed = ` +
      `${(parsed / 1e6 / seconds).toFixed(2)} MB/s; ${describeLag(probe)}`
    );
  }
  const bytes = (probe.marked?.end ?? probe.received) - receivedBefore;
  const seconds = (parsedAt - started) / 1000;
  const messages = probe.chunks - chunksBefore;
  return (
    `"${command}": ${megabytes(bytes)} in ${seconds.toFixed(2)} s = ` +
    `${(bytes / 1e6 / seconds).toFixed(1)} MB/s in ${messages} messages; ${describeLag(probe)}`
  );
}

/** How late a zero-delay timer fires in this (hidden) window. */
async function timerDelay(): Promise<string> {
  const samples: number[] = [];
  for (let index = 0; index < 20; index += 1) {
    const started = performance.now();
    await sleep(0);
    samples.push(performance.now() - started);
  }
  const average = samples.reduce((sum, sample) => sum + sample, 0) / samples.length;
  return `a zero-delay timer fires after ${average.toFixed(1)} ms on average (at most ${Math.max(...samples).toFixed(1)} ms)`;
}

async function interrupt(shell: Shell, command: string): Promise<string> {
  const { probe, tabId } = shell;
  inputTerminal(tabId, `${command}\r`);
  await sleep(FLOOD_BEFORE_INTERRUPT);
  probe.arm();
  const before = probe.received;
  const unparsed = probe.received - probe.parsed;
  const started = performance.now();
  inputTerminal(tabId, '\x03');
  inputTerminal(tabId, `${PRINT_MARKER}\r`);
  const parsedAt = await probe.markerParsed(RUN_TIMEOUT);
  const after = (probe.marked?.end ?? probe.received) - before;
  return (
    `Ctrl+C during "${command}": next command done ${((parsedAt - started) / 1000).toFixed(2)} s ` +
    `later (${megabytes(unparsed)} not yet parsed at Ctrl+C, ${megabytes(after)} more arrived); ` +
    describeLag(probe)
  );
}

/** Runs every measurement in its own shell; returns one line per measurement. */
export async function runTerminalSelfTest(connection: Connection): Promise<string[]> {
  const { client } = connection;
  const accounts = await client.call('instance.list', null);
  const account = accounts[0];
  if (!account) throw new Error('the self-test needs an account');
  const folders = await client.call('folder.list', null);
  const folder = folders.find((candidate) => candidate.instances.includes(account.instance.id));
  if (!folder) throw new Error(`the self-test needs a folder shared with ${account.instance.name}`);

  const lines = [await timerDelay()];
  const runs: [string, (shell: Shell) => Promise<string>][] = [
    ...FLOODS.map((command): [string, (shell: Shell) => Promise<string>] => [
      command,
      (shell) => flood(shell, command),
    ]),
    ...INTERRUPTS.map((command): [string, (shell: Shell) => Promise<string>] => [
      command,
      (shell) => interrupt(shell, command),
    ]),
  ];
  for (const [command, run] of runs) {
    let shell: Shell | null = null;
    try {
      shell = await openShell(connection, account.instance.id, folder.path);
      lines.push(await run(shell));
    } catch (error) {
      lines.push(`"${command}" failed: ${error instanceof Error ? error.message : String(error)}`);
    } finally {
      shell?.close();
    }
  }
  return lines;
}
