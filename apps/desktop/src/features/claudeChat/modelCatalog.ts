export interface ModelChoice {
  /** What the CLI takes: an alias from `/model`, or a full id. */
  value: string;
  name: string;
  description?: string;
}

/** The reasoning efforts the view names, lowest first; each has its words under `chat.effort`. */
export const EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'] as const;
export type Effort = (typeof EFFORTS)[number];

export function isEffort(value: string | null): value is Effort {
  return value !== null && (EFFORTS as readonly string[]).includes(value);
}

/** Until `/model` has been read, or when it can't be. */
const FALLBACK_MODELS: readonly ModelChoice[] = [
  { value: 'opus', name: 'Opus 5.5' },
  { value: 'sonnet', name: 'Sonnet 5.5' },
  { value: 'fable', name: 'Fable 5.2' },
  { value: 'haiku', name: 'Haiku 5.5' },
];

/** `/model` lists only the newest of each family; these go by their full ids. */
export const MORE_MODELS: readonly ModelChoice[] = [
  { value: 'claude-opus-5', name: 'Opus 5' },
  { value: 'claude-sonnet-5', name: 'Sonnet 5' },
  { value: 'claude-opus-4-8', name: 'Opus 4.8' },
];

/** What `/model` said; else the known list, cut down to what the CLI says this account has. */
export function mainModels(
  read: readonly ModelChoice[],
  options: readonly string[],
): readonly ModelChoice[] {
  if (read.length > 0) return read;
  if (options.length === 0) return FALLBACK_MODELS;
  return FALLBACK_MODELS.filter((model) => options.includes(model.value));
}

function capitalize(word: string): string {
  return `${word.charAt(0).toUpperCase()}${word.slice(1)}`;
}

/** `claude-opus-5-5` reads as `Opus 5.5`, and the alias `haiku` as `Haiku`. */
function prettyName(model: string): string {
  const match = model.match(/(opus|sonnet|haiku|fable)(?:-(\d+)(?:-(\d{1,2}))?)?/);
  if (!match?.[1]) return model;
  const version = match[3] ? `${match[2]}.${match[3]}` : match[2];
  return version ? `${capitalize(match[1])} ${version}` : capitalize(match[1]);
}

/** The row a model belongs to, however the CLI spells it: `sonnet`, `claude-sonnet-5-5[1m]`. */
function rowOf(model: string, rows: readonly ModelChoice[]): ModelChoice | undefined {
  const plain = model.replace(/\[.*$/, '');
  const known = [...rows, ...MORE_MODELS];
  return known.find((row) => row.value === plain || row.name === prettyName(plain));
}

export function modelRowValue(model: string | null, rows: readonly ModelChoice[]): string | null {
  if (!model) return null;
  return rowOf(model, rows)?.value ?? model;
}

export function modelLabel(model: string | null, rows: readonly ModelChoice[]): string {
  if (!model) return '';
  return rowOf(model, rows)?.name ?? prettyName(model.replace(/\[.*$/, ''));
}
