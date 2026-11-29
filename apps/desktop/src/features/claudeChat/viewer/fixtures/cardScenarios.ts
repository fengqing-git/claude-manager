// Cards as `chatModel.answered.test.ts` and `bridgeSession.answers.test.ts` play them, and the
// cards `crates/cm-chat/tests/conversation_cards.rs` expects of the engine.
import type { CardAnswer, CardAsk, ItemBody, PermissionModeId, ViewerKind } from '@/gen/proto';
import { type ChatState, markRequest } from '../../chatModel';
import { iso, START_MS as T } from './daemonLog';
import {
  assistantBody,
  noticeBody,
  permission,
  text,
  turnEnd,
  turnStart,
  user,
  userBody,
} from './messages';
import { WORDS } from './parity';
import type { Scenario } from './turnScenarios';

const card = (ask: CardAsk): ItemBody => ({ kind: 'card', ask, state: { state: 'pending' } });

function answered(
  body: ItemBody,
  answer: CardAnswer,
  by: ViewerKind,
  at: number,
  viewer?: { id: string; name?: string },
): ItemBody {
  if (body.kind !== 'card') throw new Error('not a card');
  return {
    ...body,
    state: { state: 'answered', answer, by, at: iso(at), ...(viewer ? { viewer } : {}) },
  };
}

const planReview = (plan: string): CardAsk => ({
  kind: 'planReview',
  plan,
  // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
  then: ['auto', 'acceptEdits', 'default'],
});

const approve = (then: PermissionModeId) => ({ kind: 'approve' as const, then });

const setPlanMode = (state: ChatState, id: string, planMode: 'auto') => ({
  ...state,
  items: state.items.map((item) =>
    item.kind === 'request' && item.id === id ? { ...item, planMode } : item,
  ),
});

const permissionAsk = (
  tool: string,
  subject: string,
  detail: string,
  more: object = {},
): CardAsk => ({
  kind: 'permission',
  tool,
  subject,
  options: [],
  detail,
  ...more,
});

export const answeredCards: Scenario = {
  name: 'asks for a permission, two questions and a plan, answered here and on a phone',
  play(p) {
    const { log } = p;
    p.at(T + 100).event(user('Ship it'));
    log.add('user-1', userBody('Ship it'));
    p.at(T + 200).event(turnStart('t1'));
    log.setStatus({ state: 'replying', turnStartedAt: iso(T + 200) });

    const bash = { command: 'npm test', description: 'Run the tests' };
    p.at(T + 300).bridge(
      permission('p1', 'permission', 'Bash', bash, [
        {
          type: 'addRules',
          rules: [{ toolName: 'Bash', ruleContent: 'npm test' }],
          behavior: 'allow',
          destination: 'localSettings',
        },
        { type: 'setMode', mode: 'acceptEdits', destination: 'session' },
        {
          type: 'removeRules',
          rules: [{ toolName: 'Bash' }],
          behavior: 'deny',
          destination: 'session',
        },
      ]),
    );
    log.add(
      'request-p1',
      card(
        permissionAsk('Bash', 'npm test', 'npm test', {
          description: 'Run the tests',
          options: [
            { index: 0, kind: 'rule', scope: 'local', subjects: ['Bash(npm test)'] },
            { index: 1, kind: 'mode', scope: 'session', subjects: ['acceptEdits'] },
          ],
        }),
      ),
    );
    log.setStatus({
      state: 'needsApproval',
      need: { kind: 'approval', tool: 'Bash', subject: 'npm test' },
    });
    // What the card's tool was given comes in the desktop's frame, while it waits.
    p.desktop({ cards: [{ card: 'request-p1', input: bash, canRemember: true }] });
    p.check('a permission waits', ['suggestionsAsOffered']);

    const label = WORDS.optionLabel({
      index: 0,
      kind: 'rule',
      scope: 'local',
      subjects: ['Bash(npm test)'],
      file: '.claude/settings.local.json',
    });
    p.at(T + 400).app((state) => markRequest(state, 'request-p1', 'allowed', label));
    p.bridge({ type: 'answered', id: 'p1', decision: 'allow', label });
    log.change('request-p1', (body) =>
      answered(body, { kind: 'permission', decision: 'allow', option: 0 }, 'desktop', T + 400, {
        id: 'window-1',
      }),
    );
    log.setStatus({ state: 'replying' }, ['need']);
    p.desktop({ cards: [] });

    const questions = {
      questions: [
        {
          question: 'Which database?',
          header: 'Database',
          multiSelect: false,
          options: [{ label: 'Postgres', description: 'Relational' }, { label: 'SQLite' }],
        },
        {
          question: 'Which extras?',
          multiSelect: true,
          options: [{ label: 'Cache' }, { label: 'Search' }],
        },
      ],
    };
    p.at(T + 500).bridge(permission('q1', 'question', 'AskUserQuestion', questions));
    log.add(
      'request-q1',
      card({
        kind: 'question',
        questions: [
          {
            text: 'Which database?',
            header: 'Database',
            options: [{ label: 'Postgres', description: 'Relational' }, { label: 'SQLite' }],
            isMulti: false,
          },
          {
            text: 'Which extras?',
            options: [{ label: 'Cache' }, { label: 'Search' }],
            isMulti: true,
          },
        ],
      }),
    );
    log.setStatus({ state: 'needsAnswer', need: { kind: 'questions', count: 2 } });
    p.check('two questions wait', ['cardCanRemember', 'suggestionsAsOffered']);

    // A phone answered first: the bridge took its answer, and says so with the words it gave.
    p.at(T + 600).bridge({
      type: 'answered',
      id: 'q1',
      decision: 'allow',
      label: 'SQLite、Cache, Search, Logs',
    });
    log.change('request-q1', (body) =>
      answered(
        body,
        {
          kind: 'question',
          answers: [{ labels: ['SQLite'] }, { labels: ['Cache', 'Search'], other: 'Logs' }],
        },
        'phone',
        T + 600,
        { id: 'phone-1', name: 'Zoe’s iPhone' },
      ),
    );
    log.setStatus({ state: 'replying' }, ['need']);

    const plan = {
      plan: '# Plan\n\n1. Write the code',
      planFilePath: '/home/u/.claude/plans/p.md',
    };
    p.at(T + 700).bridge(permission('pl1', 'plan', 'ExitPlanMode', plan));
    log.add('request-pl1', card(planReview(plan.plan)));
    log.setStatus({ state: 'needsPlanReview', need: { kind: 'planReview' } });
    p.at(T + 800).app((state) =>
      setPlanMode(markRequest(state, 'request-pl1', 'allowed'), 'request-pl1', 'auto'),
    );
    p.bridge({ type: 'answered', id: 'pl1', decision: 'allow', label: null });
    log.change('request-pl1', (body) =>
      answered(body, { kind: 'plan', decision: approve('auto') }, 'desktop', T + 800),
    );
    log.setStatus({ state: 'replying' }, ['need']);
    p.check('all three answered', ['cardCanRemember', 'suggestionsAsOffered', 'askedInput']);
  },
};

export const cardOutcomes: Scenario = {
  name: 'ends cards every other way: overruled, in the terminal, refused, and with a stop',
  play(p) {
    const { log } = p;
    p.at(T + 100).event(user('Clean up'));
    log.add('user-1', userBody('Clean up'));
    p.at(T + 200).event(turnStart('t1'));
    log.setStatus({ state: 'replying', turnStartedAt: iso(T + 200) });
    const waits = (tool: string, subject: string) =>
      log.setStatus({ state: 'needsApproval', need: { kind: 'approval', tool, subject } });
    const goesOn = () => log.setStatus({ state: 'replying' }, ['need']);

    p.at(T + 300).bridge(permission('p2', 'permission', 'Bash', { command: 'rm -rf build' }));
    log.add('request-p2', card(permissionAsk('Bash', 'rm -rf build', 'rm -rf build')));
    waits('Bash', 'rm -rf build');
    p.at(T + 350).app((state) => markRequest(state, 'request-p2', 'allowed'));
    log.change('request-p2', (body) =>
      answered(body, { kind: 'permission', decision: 'allow' }, 'desktop', T + 350),
    );
    goesOn();
    p.at(T + 400).event({
      kind: 'permission_settled',
      id: 'p2',
      outcome: 'denied',
      reason: 'Blocked by policy',
    });
    log.change('request-p2', (body) =>
      body.kind === 'card'
        ? {
            ...body,
            state: {
              state: 'settled',
              answer: { kind: 'permission', decision: 'allow' },
              outcome: 'denied',
              reason: 'Blocked by policy',
            },
          }
        : body,
    );

    const fetch = { url: 'https://example.com/x', prompt: 'Summarize' };
    p.at(T + 500).bridge(permission('p3', 'permission', 'WebFetch', fetch));
    log.add(
      'request-p3',
      card(permissionAsk('WebFetch', 'example.com', 'https://example.com/x\n\nprompt: Summarize')),
    );
    waits('WebFetch', 'example.com');
    p.at(T + 550).bridge({ type: 'permission_cancel', id: 'p3', reason: 'terminal' });
    log.change('request-p3', (body) =>
      body.kind === 'card' ? { ...body, state: { state: 'inTerminal' } } : body,
    );
    goesOn();

    const edit = { file_path: '/work/a.ts', old_string: 'x', new_string: 'y' };
    p.at(T + 600).bridge(permission('p5', 'permission', 'Edit', edit));
    log.add(
      'request-p5',
      card(permissionAsk('Edit', 'a.ts', '/work/a.ts\n\nold_string: x\nnew_string: y')),
    );
    waits('Edit', 'a.ts');
    // Its own input, as the frame gives it: the card draws its diff, as it did.
    p.desktop({ cards: [{ card: 'request-p5', input: edit, canRemember: true }] });
    p.check('an edit waits', ['cardCanRemember', 'permissionInput']);
    p.at(T + 650).app((state) => markRequest(state, 'request-p5', 'denied'));
    log.change('request-p5', (body) =>
      answered(body, { kind: 'permission', decision: 'deny', note: 'Use z' }, 'desktop', T + 650),
    );
    goesOn();
    p.desktop({ cards: [] });

    p.at(T + 700).bridge(permission('p4', 'permission', 'Bash', { command: 'make' }));
    log.add('request-p4', card(permissionAsk('Bash', 'make', 'make')));
    waits('Bash', 'make');
    p.at(T + 900).event(turnEnd('t1', 'aborted'));
    log.change('request-p4', (body) =>
      body.kind === 'card' ? { ...body, state: { state: 'cancelled' } } : body,
    );
    log.add('notice-2', noticeBody('turn_stopped'));
    log.add('summary-3', { kind: 'turnEnd', reason: 'stopped', files: [], durationMs: 700 });
    log.setStatus({ state: 'idle' }, ['need', 'turnStartedAt']);
    p.check('every way a card ends', ['cardCanRemember', 'permissionInput']);
  },
};

export const expiredCards: Scenario = {
  name: 'moves cards nobody answered in time to the terminal, one answered here among them',
  play(p) {
    const { log } = p;
    p.at(T + 100).event(user('Set it up'));
    log.add('user-1', userBody('Set it up'));
    p.at(T + 200).event(turnStart('t1'));
    log.setStatus({ state: 'replying', turnStartedAt: iso(T + 200) });

    const questions = {
      questions: [
        {
          question: 'Which database?',
          header: 'Database',
          options: [{ label: 'Postgres' }, { label: 'SQLite' }],
        },
      ],
    };
    p.at(T + 300).bridge(permission('q1', 'question', 'AskUserQuestion', questions));
    log.add(
      'request-q1',
      card({
        kind: 'question',
        questions: [
          {
            text: 'Which database?',
            header: 'Database',
            options: [{ label: 'Postgres' }, { label: 'SQLite' }],
            isMulti: false,
          },
        ],
      }),
    );
    log.setStatus({ state: 'needsAnswer', need: { kind: 'questions', count: 1 } });
    p.check('a question waits', ['cardCanRemember', 'askedInput']);

    // Nobody answered while the hook could wait: Claude Code asks it in the terminal now.
    p.at(T + 400).bridge({ type: 'permission_cancel', id: 'q1', reason: 'expired' });
    log.change('request-q1', (body) =>
      body.kind === 'card' ? { ...body, state: { state: 'inTerminal', isExpired: true } } : body,
    );
    log.setStatus({
      state: 'needsAnswer',
      need: { kind: 'terminal', reason: 'question', isExpired: true },
    });
    const asked = { reason: 'question', message: 'Which database?', isExpired: true } as const;
    p.desktop({ attention: asked });
    p.check('the question moved to the terminal', ['cardCanRemember', 'askedInput']);

    // The plugin tells of that same dialog: what the expiry said stands.
    p.at(T + 450).event({
      kind: 'attention',
      reason: 'question',
      message: 'Claude Code needs your input',
      skipped: false,
    });
    p.check('the plugin tells of the same dialog', ['cardCanRemember', 'askedInput']);

    // Answered in the terminal: the turn goes on, and nothing waits any more.
    p.at(T + 500).event(text('t1', '0', 'Postgres it is.'));
    log.add('text-t1-0', assistantBody('Postgres it is.'));
    log.setStatus({ state: 'replying' }, ['need']);
    p.desktop({ attention: undefined, streamChars: 'Postgres it is.'.length });
    p.check('answered in the terminal', ['cardCanRemember', 'askedInput']);

    // Answered here as the hook gave up: the bridge never took it, so the card moves too.
    p.at(T + 600).bridge(permission('p1', 'permission', 'Bash', { command: 'make' }));
    log.add('request-p1', card(permissionAsk('Bash', 'make', 'make')));
    log.setStatus({
      state: 'needsApproval',
      need: { kind: 'approval', tool: 'Bash', subject: 'make' },
    });
    p.at(T + 650).app((state) => markRequest(state, 'request-p1', 'allowed'));
    log.change('request-p1', (body) =>
      answered(body, { kind: 'permission', decision: 'allow' }, 'desktop', T + 650),
    );
    log.setStatus({ state: 'replying' }, ['need']);
    p.at(T + 700).bridge({ type: 'permission_cancel', id: 'p1', reason: 'expired' });
    p.bridge({ type: 'answer_refused', id: 'p1' });
    log.change('request-p1', (body) =>
      body.kind === 'card' ? { ...body, state: { state: 'inTerminal', isExpired: true } } : body,
    );
    log.setStatus({
      state: 'needsApproval',
      need: { kind: 'terminal', reason: 'permission', isExpired: true },
    });
    p.desktop({ attention: { reason: 'permission', message: '', isExpired: true } });
    p.check('an answer the bridge never took moved too', ['cardCanRemember', 'askedInput']);
  },
};

export const CARD_SCENARIOS: readonly Scenario[] = [answeredCards, cardOutcomes, expiredCards];
