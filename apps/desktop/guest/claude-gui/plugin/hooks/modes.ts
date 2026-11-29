// Fast mode and the output style, which the chat view's model menu switches. Both are the CLI's own
// slash commands, run as the person would type them; what is in force is read back from the
// `/config` rows, the settings, and the prompt the CLI last composed.
import type { ConfigRow, EngineInterface } from 'claude-code';
import { cutText, push } from './channel.ts';
import { runPrinting } from './printed.ts';

const MAX_TEXT_CHARS = 500;
const MAX_STYLES = 60;
const MAX_STYLE_CHARS = 100;
const CONTROL = /\p{Cc}/u;
/** The styles Claude Code documents as built in, offered when `/config` lists none. */
const DOCUMENTED_STYLES: readonly string[] = [
  'default',
  'Proactive',
  'Concise',
  'Explanatory',
  'Learning',
];
/** The CLI's own word on a switch. Its refusals start the same way ("Fast mode requires …"). */
const FAST_WORD = /\bFast mode (ON|OFF)\b/;

interface Modes {
  kind: 'modes';
  fast: boolean | null;
  outputStyle: string | null;
  outputStyles: readonly string[];
  isStyleListComplete: boolean;
  isStyleLocked: boolean;
}

/** Fast mode as this session last confirmed it; null until it did. */
let confirmedFast: boolean | null = null;
/** The style of the last prompt composed; undefined when none was composed since a change. */
let composedStyle: string | null | undefined;
/** What the view was last told. */
let told: Modes | null = null;

function styleName(value: unknown): string | null {
  if (typeof value !== 'string' || value.length === 0 || value.length > MAX_STYLE_CHARS)
    return null;
  return CONTROL.test(value) ? null : value;
}

/** A style as the view names the one in force: null for the CLI's default. */
function inForce(value: unknown): string | null {
  const name = styleName(value);
  return name === null || name.toLowerCase() === 'default' ? null : name;
}

/** One setting's value; null when it cannot be read, which is not the same as unset. */
async function settingOf($: EngineInterface, key: string): Promise<{ value: unknown } | null> {
  try {
    return { value: await $.settings.read({ key }) };
  } catch {
    return null;
  }
}

/** Whether the merged `fastMode` setting is on: the CLI removes the key when it goes off. */
async function fastSetting($: EngineInterface): Promise<boolean | null> {
  const setting = await settingOf($, 'fastMode');
  return setting === null ? null : setting.value === true;
}

async function fastNow($: EngineInterface): Promise<boolean | null> {
  if (confirmedFast !== null) return confirmedFast;
  const setting = await fastSetting($);
  if (setting !== true) return setting;
  // Opted in per session, a session starts without it whatever the setting says.
  const perSession = await settingOf($, 'fastModePerSessionOptIn');
  return perSession === null ? null : perSession.value !== true;
}

/** The `/config` row that chooses the output style, if the menu has one. */
async function styleRow($: EngineInterface): Promise<ConfigRow | undefined> {
  try {
    const rows = await $.config.list();
    return (
      rows.find((row) => row.key === 'outputStyle') ??
      rows.find((row) => /output\s*style/i.test(row.label))
    );
  } catch {
    return undefined;
  }
}

async function styleNow($: EngineInterface, row: ConfigRow | undefined): Promise<string | null> {
  if (composedStyle !== undefined) return composedStyle;
  if (typeof row?.value === 'string') return inForce(row.value);
  const setting = await settingOf($, 'outputStyle');
  return setting === null ? null : inForce(setting.value);
}

async function runCommand($: EngineInterface, command: string, args: string): Promise<string> {
  return cutText(await runPrinting($, command, args), MAX_TEXT_CHARS);
}

/** Remembers what a `/fast` run confirmed: the CLI's word, else a silent run that left the setting as asked. */
function noteFast(text: string, setting: boolean | null, asked: boolean | null) {
  const word = FAST_WORD.exec(text)?.[1];
  if (word) confirmedFast = word === 'ON';
  else if (text.trim() === '' && asked !== null && setting === asked) confirmedFast = asked;
  if (told && confirmedFast !== null) told = { ...told, fast: confirmedFast };
}

/** Tells the view which modes are in force and which styles it may offer. */
export async function readModes($: EngineInterface): Promise<Modes> {
  const row = await styleRow($);
  const offered: readonly unknown[] = Array.isArray(row?.options) ? row.options : [];
  const listed = offered
    .flatMap((option) => {
      const name = styleName(option);
      return name === null ? [] : [name];
    })
    .slice(0, MAX_STYLES);
  const isListed = listed.length > 0;
  const modes: Modes = {
    kind: 'modes',
    fast: await fastNow($),
    outputStyle: await styleNow($, row),
    outputStyles: isListed ? listed : DOCUMENTED_STYLES,
    isStyleListComplete: isListed && listed.length === offered.length,
    isStyleLocked: row?.isLocked === true,
  };
  told = modes;
  push({ ...modes });
  return modes;
}

/** Runs `/fast on|off` for the view and answers with what the CLI said and what the setting is now. */
export async function setFast($: EngineInterface, requestId: string, isOn: boolean) {
  const text = await runCommand($, 'fast', isOn ? 'on' : 'off');
  const setting = await fastSetting($);
  noteFast(text, setting, isOn);
  push({ kind: 'fast', requestId, isOn, text, setting });
}

/** A `/fast` someone else ran, typed in the terminal as a rule: the view's menu follows it. */
export async function reportTypedFast($: EngineInterface, args: string, output: string) {
  const word = args.trim().toLowerCase();
  const asked = word === 'on' ? true : word === 'off' ? false : null;
  const text = cutText(output, MAX_TEXT_CHARS);
  const setting = await fastSetting($);
  noteFast(text, setting, asked);
  push({ kind: 'fast', requestId: null, isOn: asked, text, setting });
}

/** Runs `/output-style <name>` for the view, for a style of the last list it was given alone. */
export async function setOutputStyle($: EngineInterface, requestId: string, name: string) {
  const styles = (told ?? (await readModes($))).outputStyles;
  const style = styles.find((offered) => offered.toLowerCase() === name.toLowerCase());
  if (style === undefined) {
    const text = cutText(`No output style named "${name}" is offered.`, MAX_TEXT_CHARS);
    push({ kind: 'output_style', requestId, name, current: told?.outputStyle ?? null, text });
    return;
  }
  const text = await runCommand($, 'output-style', style);
  composedStyle = undefined;
  const modes = await readModes($);
  push({ kind: 'output_style', requestId, name, current: modes.outputStyle, text });
}

/** The style may have changed by a command someone else ran: the view hears what is in force now. */
export async function reportModesChanged($: EngineInterface) {
  composedStyle = undefined;
  await readModes($);
}

/** The style the CLI composed a prompt in, the surest word on the one in force. */
export function noteOutputStyle(name: string | null) {
  const style = inForce(name);
  composedStyle = style;
  if (told === null || told.outputStyle === style) return;
  told = { ...told, outputStyle: style };
  push({ ...told });
}
