// What the person let Claude do from now on, through an option the CLI offered with a request (its
// `permission_suggestions`): a rule lets the same call through, a mode lets edits through. The CLI
// asks for none of it again.
import type { MockCliMode, MockCliSession } from '../cli';

/** The bridge passes on an index into the first eight suggestions, with a plain allow only. */
const MAX_SUGGESTIONS = 8;
const EDIT_TOOLS: ReadonlySet<string> = new Set(['Edit', 'Write', 'NotebookEdit']);
const LETS_EDITS_THROUGH: ReadonlySet<MockCliMode> = new Set([
  'acceptEdits',
  'auto',
  'bypassPermissions',
]);
const MODES: Record<string, MockCliMode> = {
  default: 'default',
  acceptEdits: 'acceptEdits',
  plan: 'plan',
  auto: 'auto',
  bypassPermissions: 'bypassPermissions',
};

interface Asked {
  kind: string;
  tool: string;
  input: unknown;
  suggestions?: readonly unknown[];
}

type Suggestion = Record<string, unknown>;

function isSuggestion(value: unknown): value is Suggestion {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** The suggestion an answer names, if it names one of the request's own. */
export function chosenSuggestion(
  suggestions: readonly unknown[],
  index: unknown,
): Suggestion | null {
  if (typeof index !== 'number' || !Number.isInteger(index)) return null;
  if (index < 0 || index >= Math.min(suggestions.length, MAX_SUGGESTIONS)) return null;
  const entry = suggestions[index];
  return isSuggestion(entry) ? entry : null;
}

const keyOf = (request: Asked) => `${request.tool}\n${JSON.stringify(request.input)}`;

export function createRememberedAnswers(session: MockCliSession) {
  const allowed = new Set<string>();

  const apply = (request: Asked, suggestion: Suggestion) => {
    if (suggestion.type === 'addRules' && suggestion.behavior === 'allow') {
      allowed.add(keyOf(request));
    } else if (suggestion.type === 'addDirectories') {
      allowed.add(keyOf(request));
    } else if (suggestion.type === 'setMode' && typeof suggestion.mode === 'string') {
      const mode = MODES[suggestion.mode];
      if (mode) session.setMode(mode);
    }
  };

  return {
    /** Whether the CLI lets this call through without asking. */
    covers(request: Asked): boolean {
      if (request.kind !== 'permission') return false;
      if (session.mode === 'bypassPermissions') return true;
      if (EDIT_TOOLS.has(request.tool) && LETS_EDITS_THROUGH.has(session.mode)) return true;
      return allowed.has(keyOf(request));
    },

    /** The person allowed the call with the option at `index`. */
    keep(request: Asked, index: unknown): void {
      const suggestion = chosenSuggestion(request.suggestions ?? [], index);
      if (suggestion) apply(request, suggestion);
    },

    /** The person allowed it for the rest of the session: every suggestion at once. */
    keepAll(request: Asked): void {
      for (const suggestion of request.suggestions ?? []) {
        if (isSuggestion(suggestion)) apply(request, suggestion);
      }
    },
  };
}
