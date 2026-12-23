// The model the session runs on. The chat view's menu switches it with the CLI's own `/model`, so
// the whole session moves: its system prompt, its context window, the terminal's header. Every
// switch, whoever made it, is told to the view from the CLI's own `PostModelSwitch`.
import type { ClassicEventOf, ClassicResultOf, EngineInterface } from 'claude-code';
import { cutText, push } from './channel.ts';
import { runPrinting } from './printed.ts';

const MAX_TEXT_CHARS = 300;

/** The view's own switch while its `/model` runs, and what the CLI said switching costs. */
interface ViewSwitch {
  /** The prompt cache was warm: the next request reads the whole conversation again. */
  isCacheWarm: boolean;
  contextTokens: number;
}

let viewSwitch: ViewSwitch | null = null;

type SwitchDecision = ClassicResultOf['classic.PreModelSwitch'];

async function sessionModel($: EngineInterface): Promise<string | null> {
  try {
    return await $.session.model();
  } catch {
    return null;
  }
}

/**
 * Runs `/model <model>` for the view, which waits until the session is idle, and answers with the
 * model in force afterwards, what the CLI said, and whether the switch let the prompt cache go.
 */
export async function switchModel($: EngineInterface, requestId: string, model: string) {
  const asked: ViewSwitch = { isCacheWarm: false, contextTokens: 0 };
  viewSwitch = asked;
  let text: string;
  try {
    text = await runPrinting($, 'model', model);
  } finally {
    viewSwitch = null;
  }
  push({
    kind: 'model',
    requestId,
    model: await sessionModel($),
    text: cutText(text.trim(), MAX_TEXT_CHARS),
    isCacheWarm: asked.isCacheWarm,
    contextTokens: asked.contextTokens,
  });
}

/**
 * The CLI is about to switch the model. The view's own switch goes through without the
 * confirmation the terminal shows while the prompt cache is warm: the view cannot show it, and the
 * person has already chosen there (the view then says what the switch costs). A hook that denies
 * or asks still has its way, and every other switch is left to the CLI.
 */
export function decideModelSwitch(
  e: ClassicEventOf['classic.PreModelSwitch'],
  decided: SwitchDecision,
): SwitchDecision {
  if (!viewSwitch) return decided;
  viewSwitch.isCacheWarm = e.prompt_cache_warm === true;
  viewSwitch.contextTokens = Number.isSafeInteger(e.context_tokens) ? e.context_tokens : 0;
  if (decided.block !== undefined || decided.permissionDecision !== undefined) return decided;
  return { ...decided, permissionDecision: 'allow' };
}

type SwitchSource = ClassicEventOf['classic.PostModelSwitch']['source'];

/** Switches Claude Code makes by itself: nobody chose the model. */
const OWN_SOURCES: ReadonlySet<SwitchSource> = new Set(['auto', 'resume']);

/** The session now runs on `model`: a `/model` typed in the terminal, fast mode, a fallback. */
export function reportModel(model: string, source: SwitchSource) {
  const isAuto = OWN_SOURCES.has(source);
  push({ kind: 'model', requestId: null, model, text: '', ...(isAuto ? { isAuto } : {}) });
}
