// What the scripted Claude Code draws besides its input box: the footer under the box, the
// `/model` dialog and stand-ins for the `/rewind` and `/mcp` menus. Program output, not interface
// copy.
import type { MockCliMode } from '../cli';
import { CYAN, DIM, fitHead, MAGENTA, RED, RESET, YELLOW } from './ansi';

const FOOTERS: Record<MockCliMode, string> = {
  default: `${DIM}? for shortcuts${RESET}`,
  acceptEdits: `${MAGENTA}⏵⏵ accept edits on${RESET} ${DIM}(shift+tab to cycle)${RESET}`,
  plan: `${CYAN}⏸ plan mode on${RESET} ${DIM}(shift+tab to cycle)${RESET}`,
  auto: `${YELLOW}⏵⏵ auto mode on${RESET} ${DIM}(shift+tab to cycle)${RESET}`,
  bypassPermissions: `${RED}⏵⏵ bypass permissions on${RESET} ${DIM}(shift+tab to cycle)${RESET}`,
  dontAsk: `${RED}⏵⏵ don't ask on${RESET} ${DIM}(shift+tab to cycle)${RESET}`,
};

/** The line under the box, which says the session's permission mode. */
export function footerFor(mode: MockCliMode): string {
  return FOOTERS[mode];
}

/** `/model` as a person types it; the chat view never does. */
export const MODEL_DIALOG: readonly string[] = [
  ' Select model',
  ' Switch between Claude models. Your pick becomes the default for new sessions. For',
  ' other/previous model names, specify with --model.',
  '',
  ' ❯ 1. Default (recommended) ✔  Opus 5.6 · Best for everyday, complex tasks',
  '   2. Opus 5.6                 For complex work and everyday tasks',
  '   3. Fable 5.2                For your toughest challenges',
  '   4. Sonnet 5.6               Most efficient for simpler tasks',
  '   5. Haiku 5.5                Fastest for quick answers',
  '   ▸  More models',
  '',
  ' ◐ Medium effort (default) ←/→ to adjust',
  '',
  ' Enter to set as default · s to use this session only · Esc to cancel',
];

export const REWIND_OPTIONS: readonly string[] = [
  'Restore code and conversation',
  'Restore conversation',
  'Restore code',
  'Never mind',
];

/** At most this many of the latest prompts are listed, as the menu scrolls in the CLI. */
const REWIND_PROMPTS = 6;

/**
 * The rewind menu's lines: the prompts the session holds, then what to restore, with `selected`
 * pointing at one of `REWIND_OPTIONS`.
 */
export function rewindMenu(prompts: readonly string[], selected: number, width: number): string[] {
  const shown = prompts.slice(-REWIND_PROMPTS).map((prompt) => {
    const line = prompt.replace(/\s+/g, ' ').trim();
    return `   ${DIM}${fitHead(line, Math.max(8, width - 6))}${RESET}`;
  });
  return [
    ' Rewind',
    ` ${DIM}Restore the code and/or conversation to the point before…${RESET}`,
    '',
    ...(shown.length > 0 ? shown : [`   ${DIM}(no prompts yet)${RESET}`]),
    '   (current)',
    '',
    ...REWIND_OPTIONS.map(
      (option, index) => `${index === selected ? ' ❯' : '  '} ${index + 1}. ${option}`,
    ),
    '',
    ` ${DIM}Enter to continue · Esc to exit${RESET}`,
  ];
}

/** A stand-in for `/mcp`: the session's servers, one of them failed, until Esc closes it. */
export const MCP_MENU: readonly string[] = [
  ' Manage MCP servers',
  '',
  ` ❯ 1. figma      ${RED}✘ failed${RESET} ${DIM}· Enter to view details${RESET}`,
  `   2. github     ${CYAN}✔ connected${RESET}`,
  `   3. team       ${CYAN}✔ connected${RESET}`,
  '',
  ` ${DIM}↑↓ to navigate · Enter to select · Esc to go back${RESET}`,
];
