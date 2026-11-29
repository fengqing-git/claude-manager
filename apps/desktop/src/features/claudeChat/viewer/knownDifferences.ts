// Where a conversation the daemon runs, as `toChatState` shows it, may differ from the same
// conversation run by the app's own reducer (`chatModel.ts`), and why. Each `changed` entry says
// exactly how: `apply` turns the old reducer's state into what the new way shows, and nothing
// else, so the parity test (`parity.test.ts`) compares everything else as it is. `notProjected`
// entries are what only the new way knows, which `ChatState` has no field for.
import type { ChatItem, ChatState } from '../chatModel';
import { offeredOptions } from '../permission/suggestions';
import { cardOfInput, headAndTail } from './fixtures/engineCuts';
import { cutUtf8, MAX_ASSISTANT_ITEM_BYTES, MAX_TOOL_OUTPUT_BYTES } from './limits';
import { permissionInput, suggestionsOf } from './toCard';

export interface CheckContext {
  /** The old reducer's state at the scenario's named moments. */
  captures: Readonly<Record<string, ChatState>>;
}

export type KnownDifference =
  | {
      kind: 'changed';
      fields: readonly string[];
      reason: string;
      apply(old: ChatState, context: CheckContext): ChatState;
    }
  | { kind: 'notProjected'; fields: readonly string[]; reason: string };

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

function mapItems(state: ChatState, change: (item: ChatItem) => ChatItem): ChatState {
  return { ...state, items: state.items.map(change) };
}

function mapRequests(state: ChatState, change: (item: RequestItem) => RequestItem): ChatState {
  return mapItems(state, (item) => (item.kind === 'request' ? change(item) : item));
}

export const KNOWN_DIFFERENCES = {
  cardCanRemember: {
    kind: 'changed',
    fields: ['items[request].canRemember'],
    reason:
      'Whether the CLI would remember an answer comes in the desktop’s frame for a permission ' +
      'card while it waits (`ChatDesktop.cards`); a question, a plan, and every card once it ' +
      'was answered or withdrawn, says nothing of it. No card reads it then: the options to ' +
      'remember an answer come from the suggestions.',
    apply: (old) =>
      mapRequests(old, (item) =>
        item.state === 'pending' && item.request === 'permission'
          ? item
          : { ...item, canRemember: false },
      ),
  },
  permissionInput: {
    kind: 'changed',
    fields: ['items[request=permission].input'],
    reason:
      'A waiting permission card’s own input comes in the desktop’s frame, a frame after the ' +
      'card, and goes once the card is answered: until then and after, the input is made again ' +
      'from the card’s `subject`, `description` and `detail`. The title, the description and ' +
      'the whole detail read as before, but an Edit, MultiEdit or Write card answered shows ' +
      'its change as text instead of a diff, an input without a command or path field has the ' +
      'detail’s first line as its title, and a detail the engine cut at 32 KiB is shown as cut, ' +
      'with the card’s own note that it is.',
    apply: (old) =>
      mapRequests(old, (item) =>
        item.request === 'permission' && item.state !== 'pending'
          ? { ...item, input: permissionInput({ ...cardOfInput(item.input), tool: item.tool }) }
          : item,
      ),
  },
  suggestionsAsOffered: {
    kind: 'changed',
    fields: ['items[request=permission].suggestions'],
    reason:
      'The contract keeps only the suggestions the app can state exactly, as options; the rest ' +
      'are null where they stood, which is how the card reads them anyway (`offeredOptions`).',
    apply: (old) =>
      mapRequests(old, (item) => ({
        ...item,
        suggestions: suggestionsOf(offeredOptions(item.suggestions)),
      })),
  },
  askedInput: {
    kind: 'changed',
    fields: ['items[request=question|plan].input'],
    reason:
      'A question or a plan card carries what the card draws (the questions, the plan), not ' +
      'every field the tool was given; the rest of the input is gone.',
    apply: (old) =>
      mapRequests(old, (item) => {
        const input = (item.input ?? {}) as Record<string, unknown>;
        if (item.request === 'plan') return { ...item, input: { plan: input.plan } };
        if (item.request !== 'question') return item;
        const questions = (input.questions as Record<string, unknown>[]).map((question) => ({
          question: question.question,
          ...(question.header === undefined ? {} : { header: question.header }),
          multiSelect: question.multiSelect === true,
          options: (question.options as Record<string, unknown>[]).map((option) => ({
            label: option.label,
            ...(option.description === undefined ? {} : { description: option.description }),
          })),
        }));
        return { ...item, input: { questions } };
      }),
  },
  longAnswer: {
    kind: 'changed',
    fields: ['items[assistant].text'],
    reason:
      'An answer longer than 64 KiB is held only to there, with `textTotal`; the tab then ' +
      'fetches the rest with `chat.itemText` (`daemonContent.ts`), which the viewer alone does ' +
      'not. The app’s own reducer kept 2 MiB.',
    apply: (old) =>
      mapItems(old, (item) =>
        item.kind === 'assistant'
          ? { ...item, text: cutUtf8(item.text, MAX_ASSISTANT_ITEM_BYTES) }
          : item,
      ),
  },
  longToolOutput: {
    kind: 'changed',
    fields: ['items[tool].output'],
    reason:
      'A call’s output longer than 16 KiB is held as its start and its end around “…”, with ' +
      '`outputTotal`; the whole is `chat.itemText`’s.',
    apply: (old) =>
      mapItems(old, (item) =>
        item.kind === 'tool'
          ? { ...item, output: headAndTail(item.output, MAX_TOOL_OUTPUT_BYTES) }
          : item,
      ),
  },
  queuePreview: {
    kind: 'changed',
    fields: ['waiting[].text'],
    reason:
      'A queued message is shown by its first 2,000 characters (`MAX_QUEUE_PREVIEW_CHARS`); the ' +
      'daemon sends the whole when its turn comes.',
    apply: (old) => ({
      ...old,
      waiting: old.waiting.map((entry) => ({
        ...entry,
        text: Array.from(entry.text).slice(0, 2000).join(''),
      })),
    }),
  },
  clearNamedLater: {
    kind: 'changed',
    fields: ['items', 'title', 'isTitlePasted', 'nextId'],
    reason:
      'After `/clear` the chat starts over at once, as the app’s own reducer shows it ' +
      '(`ChatDesktop.isClearing`), but what is said in the conversation that goes on shows only ' +
      'once the CLI names its session, with the next turn (`clear.rs`): a message sent in ' +
      'between appears then, with its turn.',
    apply: (old, { captures }) => {
      const before = captures.beforeClear;
      if (!before) throw new Error('capture `beforeClear` first');
      return { ...old, items: [], title: null, isTitlePasted: false, nextId: before.nextId };
    },
  },
  queuedHandover: {
    kind: 'changed',
    fields: ['isQueuedHandover'],
    reason:
      'Whether the prompt on its way came from the queue is the engine’s to know; nothing draws ' +
      'it, and the row it becomes says `fromQueue` as before.',
    apply: (old) => ({ ...old, isQueuedHandover: false }),
  },
  answeredBy: {
    kind: 'notProjected',
    fields: ['items[request] answered by'],
    reason:
      'Who answered a card first (`answered.by`, `answered.viewer`) is new: the app’s own ' +
      'engine had one viewer. `ChatState` has no field for it, so a card answered on a phone ' +
      'reads as answered, as it would have; the viewer keeps the card whole for the next UI.',
  },
  needAndCannotSend: {
    kind: 'notProjected',
    fields: ['status.need', 'status.cannotSend', 'status.state'],
    reason:
      'The status says what the conversation needs and why a send would not be taken; the tab ' +
      'still works its marks out from the rows as it does today (`tabActivity.ts`). Whether a ' +
      'turn’s end is unseen is the status’s (`isUnseen`), shared by every viewer.',
  },
} satisfies Record<string, KnownDifference>;

export type KnownId = keyof typeof KNOWN_DIFFERENCES;

export function applyKnown(
  old: ChatState,
  known: readonly KnownId[],
  context: CheckContext,
): ChatState {
  return known.reduce((state, id) => {
    const difference: KnownDifference = KNOWN_DIFFERENCES[id];
    return difference.kind === 'changed' ? difference.apply(state, context) : state;
  }, old);
}
