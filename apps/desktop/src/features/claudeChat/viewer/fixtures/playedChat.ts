// Test support: a chat tab whose conversation a small stand-in for the daemon runs, for views that
// need the real viewer behind them. It runs a turn when told, queues a `send` while one runs, gives
// an entry back, and takes pictures and files (`failImages`, `failFiles` make them fail). Only
// tests import this.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatImage, QueuedMessage } from '@/gen/proto';
import { DaemonError } from '@/ipc/errors';
import type { ChatDesktop } from '@/ipc/types';
import { MAX_WAITING } from '../../queue/waitingQueue';
import { startDaemonTab } from '../daemonStart';
import { FakeChatClient, freshHost, settle } from '../daemonTestKit';
import { chatRef, DaemonLog, INSTANCE, iso, START_MS } from './daemonLog';
import { DESKTOP } from './desktopFrame';

type Action = { kind: string; [field: string]: unknown };

export async function openPlayedChat(cwd = '/work') {
  const log = new DaemonLog();
  const actions: Action[] = [];
  let images = 0;
  let files = 0;
  let sends = 0;
  const isRunning = () => log.status.state !== 'idle';
  const imageOf = (id: string): ChatImage => ({ id, mediaType: 'image/png', bytes: 1 });

  const fake: FakeChatClient = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'played' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.seen', () => null)
    .answer('chat.addImage', () => {
      const id = `img-${++images}`;
      return { id, image: imageOf(id) };
    })
    // Whole in one request, as the small files of the tests go.
    .answer('chat.addFile', (params) => {
      const id = `file-${++files}`;
      return { id, path: `/home/claude/files/${id}/${(params as { name: string }).name}` };
    })
    .answer('chat.command', (params) => {
      const { key, action } = params as { key: string; action: Action };
      actions.push(action);
      if (action.kind === 'send' && isRunning()) {
        if (log.queue.length >= MAX_WAITING) {
          throw new DaemonError({ code: 'busy', message: 'full', params: { reason: 'queueFull' } });
        }
        const entry: QueuedMessage = {
          id: `q${++sends}`,
          key,
          text: String(action.text),
          images: ((action.images as string[]) ?? []).map(imageOf),
          isFailed: false,
        };
        log.setQueue([...log.queue, entry]);
        push();
        return { outcome: 'queued', position: log.queue.length };
      }
      if (action.kind === 'unqueue') {
        const entry = log.queue.find((each) => each.id === action.entry);
        if (!entry) return { outcome: 'unknown' };
        log.setQueue(log.queue.filter((each) => each !== entry));
        push();
        return action.isBackToBox
          ? { outcome: 'withdrawn', text: entry.text, images: [] }
          : { outcome: 'done' };
      }
      return { outcome: 'done' };
    });
  const push = () => {
    if (log.pending().length > 0) fake.watch.push('events', log.batch());
  };

  const tabId = useTerminalStore.getState().openTab(4, 'claude', cwd, { chat: true });
  await startDaemonTab(tabId, fake as never, freshHost('played', INSTANCE, cwd), {});
  fake.watch.watching('main:tab').push('opened', log.opened());
  await settle();

  return {
    tabId,
    fake,
    log,
    /** The `chat.command` actions this window sent, in order. */
    actions,
    sent: (kind: string) => actions.filter((action) => action.kind === kind),
    startTurn() {
      log.setStatus({ state: 'replying', turnStartedAt: iso(START_MS) });
      push();
    },
    /** A message went to the CLI and its turn has not started yet. */
    awaitTurn() {
      log.setStatus({ state: 'replying' }, ['turnStartedAt']);
      push();
    },
    endTurn() {
      log.setStatus({ state: 'idle' }, ['turnStartedAt']);
      push();
    },
    failImages() {
      fake.answer('chat.addImage', () => {
        throw new Error('no room');
      });
    },
    failFiles(error: Error = new Error('no room')) {
      fake.answer('chat.addFile', () => {
        throw error;
      });
    },
    /** What the session's desktop frame says, over the default one. */
    desktop(patch: Partial<ChatDesktop>) {
      fake.watch.push('desktop', { ...DESKTOP, chat: chatRef(), ...patch });
    },
    /** The daemon's queue, as it would stand. */
    setQueue(queue: QueuedMessage[]) {
      log.setQueue(queue);
      push();
    },
  };
}

export type PlayedChat = Awaited<ReturnType<typeof openPlayedChat>>;
