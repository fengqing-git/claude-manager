// What goes on around turns: the queue, the mode and the model, photos and `/clear`, as
// `chatStore` and the old modules did it beside the reducer.
import type { ChatImage, QueuedMessage } from '@/gen/proto';
import { type QueuedPrompt, setMode } from '../../chatModel';
import { noteSentImage } from '../viewState';
import { chatRef, DaemonLog, iso, NEXT_SESSION, START_MS as T } from './daemonLog';
import { assistantBody, text, turnEnd, turnStart, user, userBody } from './messages';
import type { Scenario } from './turnScenarios';

const waiting = (id: string, words: string, images: QueuedPrompt['images'] = []): QueuedPrompt => ({
  id,
  text: words,
  images,
  state: 'waiting',
});
const queued = (id: string, words: string, images: ChatImage[] = []): QueuedMessage => ({
  id,
  key: `key-${id}`,
  text: words,
  images,
  isFailed: false,
});
const image = (id: string): ChatImage => ({
  id,
  mediaType: 'image/png',
  bytes: 3,
  thumbnail: 'iVBORw0K',
});

export const queue: Scenario = {
  name: 'queues messages while busy, takes one back and hands the rest over as one prompt',
  play(p) {
    const { log } = p;
    p.at(T + 100).event(user('Refactor the parser'));
    log.add('user-1', userBody('Refactor the parser'));
    p.at(T + 200).event(turnStart('t1'));
    log.setStatus({ state: 'replying', turnStartedAt: iso(T + 200) });

    const long = 'x'.repeat(3000);
    p.at(T + 300).app((state) => ({ ...state, waiting: [waiting('w1', 'also check the docs')] }));
    log.setQueue([queued('w1', 'also check the docs')]);
    p.at(T + 400).app((state) => ({
      ...state,
      waiting: [...state.waiting, waiting('w2', 'and the tests')],
    }));
    log.setQueue([...log.queue, queued('w2', 'and the tests')]);
    p.at(T + 500).app((state) => ({ ...state, waiting: [...state.waiting, waiting('w3', long)] }));
    log.setQueue([...log.queue, queued('w3', long.slice(0, 2000))]);
    p.check('three wait', ['queuePreview']);

    p.at(T + 600).app((state) => ({
      ...state,
      waiting: state.waiting.filter((entry) => entry.id !== 'w2'),
    }));
    log.setQueue(log.queue.filter((entry) => entry.id !== 'w2'));
    p.at(T + 700).event(turnEnd('t1'));
    p.app((state) => ({ ...state, awaitingTurn: true, isQueuedHandover: true, waiting: [] }));
    log.add('summary-2', { kind: 'turnEnd', reason: 'done', files: [], durationMs: 500 });
    log.setStatus({ state: 'replying' }, ['turnStartedAt']);
    log.setQueue([]);
    p.check('handed over', ['queuedHandover']);

    const joined = `also check the docs\n\n${long}`;
    p.at(T + 900).event(user(joined));
    log.add('user-3', { kind: 'user', text: joined, images: [], fromQueue: true });
    p.at(T + 1000).event(turnStart('t2'));
    log.setStatus({ turnStartedAt: iso(T + 1000) });
    p.check('the queued messages are the next turn');
  },
};

export const controls: Scenario = {
  name: 'goes into plan mode, switches the model and the effort, and leaves plan mode',
  play(p) {
    const { log } = p;
    p.at(T + 100).app((state) => setMode(state, 'plan'));
    log.setControls({ mode: 'plan' });
    p.check('in plan mode');

    p.at(T + 200).app((state) => ({ ...state, switchingModel: 'sonnet' }));
    log.setControls({ switching: { model: 'sonnet' } });
    p.check('a model on its way');
    p.at(T + 300).event({
      kind: 'model',
      requestId: 'm1',
      model: 'claude-sonnet-5-5',
      text: 'Set model to Sonnet 5.5',
    });
    p.app((state) => ({ ...state, switchingModel: null, pickedModel: 'sonnet' }));
    log.setControls({ model: 'claude-sonnet-5-5' }, ['switching']);

    p.at(T + 400).app((state) => ({ ...state, switchingEffort: 'high' }));
    log.setControls({ switching: { effort: 'high' } });
    p.at(T + 500).event({
      kind: 'effort',
      requestId: 'm2',
      level: 'high',
      text: 'Set effort to high',
    });
    p.app((state) => ({ ...state, switchingEffort: null }));
    log.setControls({ effort: 'high' }, ['switching']);

    // The rows of `/model` read already stand for the models: the CLI's list changes nothing.
    p.event({ kind: 'models', options: ['opus', 'sonnet', 'haiku'] });
    p.app((state) => ({
      ...state,
      modelChoices: [
        { value: 'opus', name: 'Opus 5.5', description: 'For the hardest work' },
        { value: 'sonnet', name: 'Sonnet 5.5' },
      ],
    }));
    log.setControls({
      pickedModel: 'sonnet',
      modelOptions: ['opus', 'sonnet', 'haiku'],
      models: [
        { id: 'opus', label: 'Opus 5.5', description: 'For the hardest work' },
        { id: 'sonnet', label: 'Sonnet 5.5' },
      ],
    });
    p.at(T + 600).app((state) => setMode(state, 'acceptEdits'));
    log.setControls({ mode: 'acceptEdits' });
    p.check('switched');

    p.at(T + 700).event({ kind: 'effort', requestId: null, level: 'auto', text: 'Effort is auto' });
    log.setControls({}, ['effort']);
    p.at(T + 800).event({ kind: 'step', model: 'claude-sonnet-5-5', effort: 'max' });
    log.setControls({ effort: 'max' });
    p.check('as the CLI said');
  },
};

export const photos: Scenario = {
  name: 'sends photos, and queues one whose photo then fails',
  play(p) {
    const { log } = p;
    const file = new Blob(['png']);
    p.at(T + 100).app((state) => ({
      ...state,
      sentImages: ['blob:a1', 'blob:a2'],
      awaitingTurn: true,
    }));
    p.screen((view) =>
      noteSentImage(noteSentImage(view, 'img1', { preview: 'blob:a1', file, ext: 'png' }), 'img2', {
        preview: 'blob:a2',
        file,
        ext: 'png',
      }),
    );
    log.setStatus({ state: 'replying' });
    p.at(T + 200).event(user('[Image #1] [Image #2] look at these', 2));
    log.add('user-1', {
      kind: 'user',
      text: 'look at these',
      images: [image('img1'), image('img2')],
      fromQueue: false,
    });
    p.at(T + 300).event(turnStart('t1'));
    log.setStatus({ turnStartedAt: iso(T + 300) });

    const pending = { id: 'img3', ext: 'png', preview: 'blob:a3', file };
    p.at(T + 400).app((state) => ({
      ...state,
      waiting: [waiting('w1', 'and this one', [pending])],
    }));
    p.screen((view) => noteSentImage(view, 'img3', { preview: 'blob:a3', file, ext: 'png' }));
    log.setQueue([queued('w1', 'and this one', [image('img3')])]);
    p.check('photos sent, and one waiting');

    p.at(T + 500).app((state) => ({
      ...state,
      waiting: state.waiting.map((entry) => ({ ...entry, state: 'failed' as const })),
    }));
    log.setQueue(log.queue.map((entry) => ({ ...entry, isFailed: true })));
    p.check('its photo could not be attached');
  },
};

export const clear: Scenario = {
  name: 'clears the conversation and goes on as the next one',
  play(p) {
    const { log } = p;
    p.at(T + 100).event(user('first'));
    log.add('user-1', userBody('first'));
    p.at(T + 200).event(turnStart('t1'));
    log.setStatus({ state: 'replying', turnStartedAt: iso(T + 200) });
    p.at(T + 250).event({ kind: 'plan', items: [{ content: 'Step', status: 'in_progress' }] });
    p.desktop({ plan: [{ content: 'Step', status: 'inProgress' }] });
    p.at(T + 300).event(text('t1', '0', 'Done.'));
    log.add('text-t1-0', assistantBody('Done.'));
    p.desktop({ streamChars: 'Done.'.length });
    p.at(T + 500).event(turnEnd('t1'));
    log.close('text-t1-0');
    log.add('summary-2', { kind: 'turnEnd', reason: 'done', files: [], durationMs: 300 });
    log.setStatus({ state: 'idle' }, ['turnStartedAt']);
    p.seen().capture('beforeClear');

    p.at(T + 600).event({ kind: 'command_output', name: 'clear', args: '', text: '' });
    // The frame is already the next conversation's (`Desktop::cleared`), said to be so.
    p.desktop({ plan: [], isClearing: true });
    p.check('cleared');

    const next = new DaemonLog(chatRef(NEXT_SESSION), 'epoch1-1', 3);
    p.at(T + 700).event(user('second'));
    next.at(T + 700).add('user-3', userBody('second'));
    p.check('a message after it', ['clearNamedLater']);

    p.at(T + 800).event(turnStart('t2', NEXT_SESSION));
    next.at(T + 800).setStatus({ state: 'replying', turnStartedAt: iso(T + 800) });
    // The next conversation's desktop goes on, as `Desktop::cleared` and the turn's start leave it.
    p.follow(next, { plan: [], streamChars: 0, isClearing: false });
    p.check('the next conversation');
  },
};

export const SESSION_SCENARIOS: readonly Scenario[] = [queue, controls, photos, clear];
