// A check command as the steps the team file shows. The daemon runs it with `sh -lc`, so the
// steps are only a view: a command splits into them only where every step is plain, or one whole
// `( … )` group, joined at the top level by ` && `, so that taking one out or adding one never
// changes what the others mean and no step's failure can hide another's. Anything else is one
// whole command, shown and edited as it is.

const SEPARATOR = ' && ';

type Quote = "'" | '"' | null;

/** An `&` that redirects (`2>&1`, `>&2`, `&>log`) rather than running something in the background. */
function isRedirect(text: string, index: number): boolean {
  const before = text[index - 1];
  return before === '>' || before === '<' || text[index + 1] === '>';
}

/**
 * Whether a step is plain: words, quotes and redirections, with no shell control at all — no
 * `;`, `|`, `&`, `#`, parentheses, braces, newline, backtick, `$(` or backslash outside single
 * quotes, and no substitution or escape inside double quotes. Quotes must close.
 */
export function isPlainStep(step: string): boolean {
  let quote: Quote = null;
  for (let index = 0; index < step.length; index += 1) {
    const char = step[index];
    const next = step[index + 1];
    if (quote === "'") {
      if (char === "'") quote = null;
      continue;
    }
    if (quote === '"') {
      if (char === '"') quote = null;
      else if (char === '`' || char === '\\' || (char === '$' && next === '(')) return false;
      continue;
    }
    if (char === "'" || char === '"') quote = char;
    else if (char === '$' && next === '(') return false;
    else if (char === '&' && isRedirect(step, index)) continue;
    else if (char !== undefined && ';|&#(){}\n\r`\\'.includes(char)) return false;
  }
  return quote === null && step.trim() !== '';
}

/**
 * Whether a step is one whole group, `( … )`: a subshell whose exit status is the step's, so what
 * it does inside stays inside. It may hold `&&`, `||`, `;` and pipes, but no comment, newline,
 * backtick, `$(`, brace or lone `&`; quotes and inner parentheses must balance.
 */
export function isGroupStep(step: string): boolean {
  if (!step.startsWith('(') || !step.endsWith(')')) return false;
  if (/[#\n\r`{}\\]|\$\(/.test(step)) return false;
  let quote: Quote = null;
  let depth = 0;
  for (let index = 0; index < step.length; index += 1) {
    const char = step[index];
    if (quote) {
      if (char === quote) quote = null;
      continue;
    }
    if (char === "'" || char === '"') quote = char;
    else if (char === '(') depth += 1;
    else if (char === ')') {
      depth -= 1;
      // The group closes only at the very end: `(a) && (b)` is two steps, not one.
      if (depth === 0 && index !== step.length - 1) return false;
      if (depth < 0) return false;
    } else if (char === '&') {
      const isPair = step[index + 1] === '&' || step[index - 1] === '&';
      if (!isPair && !isRedirect(step, index)) return false;
    }
  }
  return quote === null && depth === 0;
}

const isStep = (step: string) => isPlainStep(step) || isGroupStep(step);

/** Where `&&` joins at the top level: outside quotes and parentheses. */
function topLevelJoins(command: string): number[] | null {
  const joins: number[] = [];
  let quote: Quote = null;
  let depth = 0;
  for (let index = 0; index < command.length; index += 1) {
    const char = command[index];
    if (quote) {
      if (char === quote) quote = null;
      continue;
    }
    if (char === "'" || char === '"') quote = char;
    else if (char === '(') depth += 1;
    else if (char === ')') depth -= 1;
    else if (depth === 0 && char === '&' && command[index + 1] === '&') {
      joins.push(index);
      index += 1;
    }
    if (depth < 0) return null;
  }
  return quote === null && depth === 0 ? joins : null;
}

/**
 * A command's steps, or null when it is not a clean list of them and shows as one whole command.
 * Joining the steps again gives back exactly what was kept.
 */
export function stepsOf(command: string): string[] | null {
  if (command.trim() === '') return [];
  if (command !== command.trim()) return null;
  const joins = topLevelJoins(command);
  if (!joins) return null;
  const steps: string[] = [];
  let start = 0;
  for (const at of joins) {
    // Exactly one space each side, so that joining again changes nothing.
    if (command.slice(at - 1, at + 3) !== SEPARATOR) return null;
    steps.push(command.slice(start, at - 1));
    start = at + 3;
  }
  steps.push(command.slice(start));
  return steps.every((step) => step === step.trim() && isStep(step)) ? steps : null;
}

/** The steps as one command again; none removes the check. */
export function joinSteps(steps: readonly string[]): string {
  return steps.join(SEPARATOR);
}

export type StepRefusal = 'empty' | 'comment' | 'newline' | 'complex';

export type PreparedStep = { kind: 'ok'; step: string } | { kind: 'refused'; reason: StepRefusal };

/**
 * A step as the person typed it, made safe to join: kept as it is when plain or one group,
 * wrapped as `( step )` when it uses shell control, refused when wrapping cannot keep it whole —
 * a comment or a newline would swallow the closing parenthesis and every step after it.
 */
export function prepareStep(input: string): PreparedStep {
  const step = input.trim();
  if (step === '') return { kind: 'refused', reason: 'empty' };
  if (/[\n\r]/.test(step)) return { kind: 'refused', reason: 'newline' };
  if (isStep(step)) return { kind: 'ok', step };
  if (step.includes('#')) return { kind: 'refused', reason: 'comment' };
  const wrapped = `( ${step} )`;
  return isGroupStep(wrapped)
    ? { kind: 'ok', step: wrapped }
    : { kind: 'refused', reason: 'complex' };
}
