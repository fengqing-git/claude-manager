import { inputTerminal, readTerminalTail } from '@/features/terminal/terminalRegistry';
import { useChatStore } from './chatStore';
import type { ModelChoice } from './modelCatalog';
import { isDaemonTab } from './viewer/engineSwitch';

// No plugin call gives the models' versions. `/model` shows them, so this opens it in the terminal
// behind the chat, reads the screen and cancels, as a person would.

const TITLE = 'Select model';
const TAIL_ROWS = 40;
const STARTUP_MS = 800;
const POLL_MS = 100;
const OPEN_WAIT_MS = 10_000;
const DRAW_MS = 200;
const CLOSE_MS = 300;
const OUTPUT_WAIT_MS = 5_000;
const OPEN_COMMAND = '\u001b[200~/model\u001b[201~';
const CANCEL = '\u001b';

const ROW = /^\s*(?:❯\s*)?\d+\.\s+(\S.*)$/;
/** `Fable 5.2   For your toughest challenges`: the name, then what it is for. */
const NAMED_ROW = /^([A-Z][A-Za-z]* \d+(?:\.\d+)?)(\s*\([^)]*\))?\s*✔?(?:\s{2,}(\S.*))?$/;
/** `Fable   Fable 5.1 · Most capable…`: the alias to pass, then the name and what it is for. */
const ALIASED_ROW = /^([A-Za-z][\w-]*)(\s*\([^)]*\))?\s*✔?\s+(\S.*)$/;
const CONTINUATION = /^\s{8,}\S/;
const MODEL_NAME = /^[A-Z][A-Za-z]* \d+(?:\.\d+)?$/;

interface Row {
  /** What the CLI takes for it: the alias the row shows, or else its family, `fable`. */
  value: string;
  name: string;
  isVariant: boolean;
  text: string;
}

function rowOf(rest: string): Row | null {
  const named = NAMED_ROW.exec(rest);
  if (named?.[1]) {
    const name = named[1];
    return {
      value: (name.split(' ')[0] ?? '').toLowerCase(),
      name,
      isVariant: named[2] !== undefined,
      text: named[3] ?? '',
    };
  }
  const aliased = ALIASED_ROW.exec(rest);
  if (!aliased?.[1]) return null;
  const [name = '', ...notes] = (aliased[3] ?? '').split(' · ');
  return {
    value: aliased[1].toLowerCase(),
    name: name.trim(),
    isVariant: aliased[2] !== undefined,
    text: notes.join(' · '),
  };
}

/**
 * The plain model rows: `Default` and the `(1M context)` variants are not models of their own.
 * Reads both the CLI's current dialog, which names each model, and the older one, which led with
 * its alias.
 */
export function parseModelDialog(screen: string): readonly ModelChoice[] {
  const lines = screen.split('\n');
  const start = lines.findLastIndex((line) => line.includes(TITLE));
  if (start < 0) return [];
  const rows: Row[] = [];
  let last: Row | null = null;
  for (const line of lines.slice(start + 1)) {
    const match = ROW.exec(line);
    if (match) {
      last = rowOf(match[1] ?? '');
      if (last) rows.push(last);
    } else if (last && CONTINUATION.test(line)) {
      last.text += ` ${line.trim()}`;
    } else {
      last = null;
    }
  }
  const seen = new Set<string>();
  return rows.flatMap((row): ModelChoice[] => {
    if (row.isVariant || !MODEL_NAME.test(row.name) || seen.has(row.value)) return [];
    seen.add(row.value);
    // A price there is the CLI's list price, not necessarily what this account pays.
    const description = row.text
      .split(' · ')
      .map((part) => part.trim())
      .filter((note) => note && !note.includes('$'))
      .join(' · ');
    return [{ value: row.value, name: row.name, ...(description ? { description } : {}) }];
  });
}

const sleep = (milliseconds: number) =>
  new Promise((resolve) => window.setTimeout(resolve, milliseconds));

function isIdle(tabId: string): boolean {
  const chat = useChatStore.getState().chats[tabId];
  return chat?.phase === 'active' && chat.pane === 'chat' && !chat.isRunning && !chat.items.length;
}

async function waitForDialog(tabId: string): Promise<boolean> {
  const deadline = Date.now() + OPEN_WAIT_MS;
  while (Date.now() < deadline) {
    if (readTerminalTail(tabId, TAIL_ROWS).includes(TITLE)) return true;
    await sleep(POLL_MS);
  }
  return false;
}

const reads = new Map<string, Promise<void>>();

async function read(tabId: string): Promise<void> {
  const store = useChatStore.getState();
  store.setModelRead(tabId, 'reading');
  await sleep(STARTUP_MS);
  if (!isIdle(tabId)) {
    store.setModelRead(tabId, 'done');
    return;
  }
  inputTerminal(tabId, OPEN_COMMAND);
  await sleep(POLL_MS);
  inputTerminal(tabId, '\r');
  // Only an open dialog gets Esc: anywhere else it would interrupt whatever is running.
  if (!(await waitForDialog(tabId))) {
    store.setModelRead(tabId, 'done');
    return;
  }
  await sleep(DRAW_MS);
  store.setModelChoices(tabId, parseModelDialog(readTerminalTail(tabId, TAIL_ROWS)));
  inputTerminal(tabId, CANCEL);
  await sleep(CLOSE_MS);
  // Closing it reports a command's end, which ends the reading; this is in case it never does.
  window.setTimeout(() => {
    if (useChatStore.getState().chats[tabId]?.modelRead === 'reading') {
      useChatStore.getState().setModelRead(tabId, 'done');
    }
  }, OUTPUT_WAIT_MS);
}

/** Reads `/model` once for a new session, while nothing else is going on in it. */
export function readModelChoices(tabId: string): Promise<void> {
  // The daemon reads `/model` itself: nothing is typed into its tab's terminal from here.
  if (isDaemonTab(tabId)) return Promise.resolve();
  const running = reads.get(tabId);
  if (running) return running;
  const reading = read(tabId).finally(() => reads.delete(tabId));
  reads.set(tabId, reading);
  return reading;
}

/** Resolves once the dialog is closed, so that nothing typed into the terminal lands in it. */
export function dialogClosed(tabId: string): Promise<void> {
  return reads.get(tabId) ?? Promise.resolve();
}
