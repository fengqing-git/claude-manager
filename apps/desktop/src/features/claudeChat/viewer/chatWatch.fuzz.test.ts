// Whatever becomes of a tab's watch, and in whatever order: at every moment what shows is one run
// of what was said in that conversation, none left out, none twice, nothing of another one. What
// the person sends meanwhile is said once, or is still theirs to send.
//
// Did a change of the viewer alter what a conversation shows, or what is asked of the daemon? Run
// this at both commits with CM_WATCH_RUNS=160: the same marks are the same pictures and questions.
// The app's types leave Node out (`tsconfig.json`): what this needs of it comes in untyped.
// @ts-expect-error
import { createHash } from 'node:crypto';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { Provider } from '@/gen/proto';
import { readDraft, setDraftText } from '../draft/draftStore';
import { linkOf } from './daemonLink';
import { sendDraft } from './daemonSend';
import { daemonChatOf } from './daemonStore';
import { random } from './fixtures/fuzzItems';
import { type Begun, type PlayedDaemon, playDaemon, type Step } from './fixtures/watchedDaemon';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
  disposeTerminal: vi.fn(),
}));

// @ts-expect-error
const asked = Number(process.env.CM_WATCH_RUNS);
const RUNS = asked || 40;
const STEPS = 60;
const WATCH: readonly Step[] = [
  ...(['say', 'say', 'say', 'flush', 'flush', 'tooLarge'] as const),
  ...(['drop', 'fallBehind', 'connect', 'wait'] as const),
];

interface Scene {
  name: string;
  provider: Provider;
  begun: Begun;
  more: readonly Step[];
}
const SCENES: readonly Scene[] = [
  { name: 'new with Claude', provider: 'claude', begun: 'new', more: [] },
  { name: 'taken up with Claude', provider: 'claude', begun: 'resumed', more: [] },
  { name: 'cleared', provider: 'claude', begun: 'resumed', more: ['clear'] },
  { name: 'a fork with Claude, named once', provider: 'claude', begun: 'fork', more: ['name'] },
  { name: 'taken up with Codex', provider: 'codex', begun: 'resumed', more: [] },
  { name: 'new with Codex', provider: 'codex', begun: 'new', more: ['name'] },
  { name: 'named again by Codex', provider: 'codex', begun: 'resumed', more: ['name'] },
  { name: 'taken up with Antigravity', provider: 'antigravity', begun: 'resumed', more: [] },
  { name: 'new with Antigravity', provider: 'antigravity', begun: 'new', more: ['name'] },
];

/** Tells what a scene came to, for another commit's to be held against. */
function mark(name: string, shown: readonly string[], questions: readonly string[]): void {
  if (!asked) return;
  const markOf = (lines: readonly string[]) =>
    createHash('sha256').update(lines.join('\n')).digest('hex').slice(0, 12);
  // @ts-expect-error
  process.stdout.write(`${name}: shown ${markOf(shown)}, asked ${markOf(questions)}\n`);
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
});
afterEach(() => {
  vi.useRealTimers();
  useTerminalStore.getState().closeAll();
});

/** All is quiet, and more is said: the tab stands where the conversation does, and asks no more. */
async function expectSettled(played: PlayedDaemon, about: object): Promise<void> {
  await played.quiet();
  played.steps.say();
  await played.quiet();
  const watches = played.fake.watches.length;
  await played.quiet();
  const texts = played.shown();
  const { chat, said } = played.live();
  expect({
    ...about,
    last: texts.at(-1),
    isWhole: played.isRun(texts, true),
    link: linkOf(played.id)?.chat,
    viewer: daemonChatOf(played.id)?.viewer.chat,
    watches: played.fake.watches.length,
  }).toEqual({ ...about, last: said.at(-1), isWhole: true, link: chat, viewer: chat, watches });
}

it.each(SCENES)('shows what was said, in any order of it: $name', async (scene) => {
  const { name, provider, begun, more } = scene;
  const kinds: readonly Step[] = [...WATCH, 'rebuild', 'scrollUp', ...more];
  const pictures: string[] = [];
  const questions: string[] = [];
  for (let seed = 1; seed <= RUNS; seed += 1) {
    const r = random(seed);
    const played = await playDaemon(provider, begun, seed);
    const done: Step[] = [];
    for (let at = 0; at < STEPS; at += 1) {
      const step = r.below(2) === 0 ? 'deliver' : r.pick(kinds);
      done.push(step);
      const before = played.fake.watches.length;
      await played.take(played.steps[step]);
      const texts = played.shown();
      pictures.push(texts.join('|'));
      const opened = played.fake.watches.length - before;
      const is = { isRun: played.isRun(texts), isAskedInCircles: opened > 2 };
      expect({ seed, done, texts, ...is }).toMatchObject({ isRun: true, isAskedInCircles: false });
    }
    await expectSettled(played, { seed, done });
    pictures.push(played.shown().join('|'));
    questions.push(...played.asked);
    played.close();
  }
  mark(name, pictures, questions);
});

describe('what the person sends meanwhile', () => {
  // `/clear` takes what was on its way along to the next conversation, which this does not play.
  const scenes = SCENES.filter(({ more }) => !more.includes('clear'));

  it.each(scenes)('is said once, or is still theirs to send: $name', async (scene) => {
    const { provider, begun, more } = scene;
    const kinds = [...WATCH, 'press', 'press', 'press', ...more] as const;
    for (let seed = 1; seed <= RUNS; seed += 1) {
      const r = random(seed + 10_000);
      const played = await playDaemon(provider, begun, seed, r);
      await played.quiet();
      const box = () => readDraft(played.id).text;
      const sent: string[] = [];
      let isGoing = false;
      // One at a time: two that come back at once would stand in the box as one.
      const press = () => {
        if (isGoing) return;
        // What came back stands in the box: it is that which goes again.
        if (box() === '') {
          sent.push(`message ${sent.length + 1} of the person`);
          setDraftText(played.id, sent.at(-1) ?? '');
        }
        isGoing = true;
        void sendDraft(played.id, false).finally(() => {
          isGoing = false;
        });
      };
      const done: string[] = [];
      for (let at = 0; at < STEPS; at += 1) {
        const step = r.below(3) === 0 ? 'deliver' : r.pick(kinds);
        done.push(step);
        await played.take(step === 'press' ? press : played.steps[step]);
      }
      await played.quiet();
      const timesSaid = (words: string) =>
        played.live().said.filter((text) => text === words).length;
      const held = sent.map((words) => timesSaid(words) + (box().includes(words) ? 1 : 0));
      expect({ seed, done, held }).toEqual({ seed, done, held: sent.map(() => 1) });

      // What did not go goes once the person presses again.
      for (let again = 0; again < 12 && box() !== ''; again += 1) {
        press();
        await played.quiet();
      }
      const said = sent.map(timesSaid);
      expect({ seed, done, box: box(), said }).toEqual({
        seed,
        done,
        box: '',
        said: sent.map(() => 1),
      });
      expect(played.isRun(played.shown(), true)).toBe(true);
      played.close();
    }
  });
});
