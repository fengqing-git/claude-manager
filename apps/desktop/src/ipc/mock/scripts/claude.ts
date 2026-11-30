// A short scripted Claude Code session: welcome screen, an input box that echoes what
// you type, and canned answers. Output text is program output, not interface copy.
import { MockCliSession, type MockFillOutcome } from '../cli';
import {
  CLAUDE,
  CLEAR_DOWN,
  CLEAR_LINE,
  CLEAR_SCREEN,
  column,
  DIM,
  displayWidth,
  fitTail,
  GRAY,
  HIDE_CURSOR,
  hasCjk,
  PROMPT_BAND,
  pad,
  RESET,
  SHOW_CURSOR,
  TO_ROW_END,
  up,
} from './ansi';
import { answerFor, type Block, commandReply, welcomeScreen } from './claudeReplies';
import { footerFor, MCP_MENU, MODEL_DIALOG, REWIND_OPTIONS, rewindMenu } from './claudeScreens';
import type { ProgramContext, ScriptProgram } from './program';

/** Control characters other than the newline a paste may contain. */
function hasControl(text: string): boolean {
  return [...text].some((character) => {
    const code = character.codePointAt(0) ?? 0;
    return (code < 0x20 && code !== 0x0a) || code === 0x7f;
  });
}

const SPINNER = ['·', '✢', '✳', '✶', '✻', '✽', '✻', '✶', '✳', '✢'];
const NEWLINE = '\r\n';
const SHIFT_TAB = '\x1b[Z';
const PASTE_START = '\x1b[200~';
const PASTE_END = '\x1b[201~';
const UP = '\x1b[A';
const DOWN = '\x1b[B';
/** A pasted path the CLI attaches as an image: one line, ending in an image type. */
const IMAGE_PATH = /^\/\S+\.(?:png|jpe?g|gif|webp)$/i;

/** A dialog that takes the keys while it is open. */
interface Dialog {
  key(text: string): void;
}

/**
 * `failure` is what a `claude` that could not start prints before it exits. `session` is what it
 * shares with the tab's chat bridge: the permission mode and the prompts.
 */
export function createClaudeProgram(
  context: ProgramContext,
  failure: string | null = null,
  session: MockCliSession = new MockCliSession(),
): ScriptProgram {
  let lines = [''];
  let busy = false;
  let disposed = false;
  let boxDrawn = false;
  let interruptArmed = false;
  /** Images attached to what the box holds. */
  let images = 0;
  let dialog: Dialog | null = null;
  /** Enter came while Claude was still answering: the box's text goes in once it is back. */
  let isEnterDue = false;

  const write = (text: string) => {
    if (!disposed) context.write(text);
  };
  const boxWidth = () => Math.max(24, context.columns() - 1);

  /** Draws the input box from the cursor's line and leaves the cursor after the text. */
  function drawBox(hint = footerFor(session.mode)): void {
    const width = boxWidth();
    const inner = width - 2;
    const textWidth = inner - 4;
    let output = `${HIDE_CURSOR}${GRAY}╭${'─'.repeat(inner)}╮${RESET}${NEWLINE}`;
    lines.forEach((line, index) => {
      const prefix = index === 0 ? '> ' : '  ';
      const empty = lines.length === 1 && line.length === 0;
      const visible = empty
        ? `${DIM}${pad('Try "how does <filepath> work?"', textWidth).slice(0, textWidth)}${RESET}`
        : pad(fitTail(line, textWidth), textWidth);
      output += `${GRAY}│${RESET} ${prefix}${visible} ${GRAY}│${RESET}${NEWLINE}`;
    });
    output += `${GRAY}╰${'─'.repeat(inner)}╯${RESET}${NEWLINE}`;
    output += `  ${hint}`;
    const last = lines.at(-1) ?? '';
    const cursorColumn =
      5 + (lines.length === 1 && last === '' ? 0 : displayWidth(fitTail(last, textWidth)));
    output += `${up(2)}${column(cursorColumn)}${SHOW_CURSOR}`;
    write(output);
    boxDrawn = true;
  }

  /** Moves from the cursor's input line back to the top of the box and clears it. */
  function eraseBox(): void {
    if (!boxDrawn) return;
    write(`${up(lines.length)}\r${CLEAR_DOWN}`);
    boxDrawn = false;
  }

  function respond(prompt: string): void {
    busy = true;
    eraseBox();
    const echoed = prompt
      .split('\n')
      .map((line) => `${PROMPT_BAND}${GRAY}> ${line}${TO_ROW_END}${RESET}`)
      .join(NEWLINE);
    write(`${echoed}${NEWLINE}${NEWLINE}`);
    lines = [''];

    const line = prompt.trim();
    const handled = commandReply(context, line) ?? ranCommand(line);
    if (handled === null && !line.startsWith('/')) {
      session.typed({ text: line, images });
    }
    images = 0;
    if (handled === 'exit') {
      context.exit(0);
      return;
    }
    if (handled === 'clear') {
      write(CLEAR_SCREEN);
      idle();
      return;
    }

    const blocks = handled ?? answerFor(context, prompt);
    const thinking = hasCjk(prompt) ? '思考中…' : 'Thinking…';
    let frame = 0;
    const spinFrames = handled ? 0 : 12;
    const spin = () => {
      if (disposed) return;
      if (frame < spinFrames) {
        const glyph = SPINNER[frame % SPINNER.length] ?? '✻';
        write(
          `\r${CLEAR_LINE}${CLAUDE}${glyph} ${thinking}${RESET} ${DIM}(esc to interrupt)${RESET}`,
        );
        frame += 1;
        context.schedule(110, spin);
        return;
      }
      write(`\r${CLEAR_LINE}`);
      emitBlocks(blocks, 0);
    };
    spin();
  }

  /** What a slash command the bridge knows of prints, as a block of the CLI's output. */
  function ranCommand(line: string): Block[] | null {
    if (!line.startsWith('/')) return null;
    const said = session.ran(line);
    if (said === null) return null;
    return said === '' ? [] : [[`${DIM}  ⎿  ${said}${RESET}`]];
  }

  /** Claude is done answering: the box is back, and takes a prompt that waited for it. */
  function idle(): void {
    busy = false;
    drawBox();
    if (!isEnterDue) return;
    isEnterDue = false;
    handleKey('\r');
  }

  function emitBlocks(blocks: Block[], index: number): void {
    if (disposed) return;
    const block = blocks[index];
    if (!block) {
      idle();
      return;
    }
    write(block.join(NEWLINE) + NEWLINE + NEWLINE);
    context.schedule(320, () => emitBlocks(blocks, index + 1));
  }

  /** Erases the box with its current height, applies a change, and draws it again. */
  function update(change: () => void, hint?: string): void {
    eraseBox();
    change();
    drawBox(hint);
  }

  /** Draws `content` where the box was and hands it the keys; `close` erases it again. */
  function openDialog(content: readonly string[], keys: (text: string) => void): void {
    eraseBox();
    lines = [''];
    images = 0;
    write(content.join(NEWLINE));
    dialog = { key: keys };
  }

  function closeDialog(height: number, after = ''): void {
    dialog = null;
    write(`${up(height - 1)}\r${CLEAR_DOWN}${after}`);
    drawBox();
  }

  /** The part of `/model` the chat view reads: open, look, cancel. */
  function openModelDialog(): void {
    openDialog(MODEL_DIALOG, (text) => {
      if (text !== '\x1b') return;
      closeDialog(
        MODEL_DIALOG.length,
        `${DIM}  ⎿  Kept model as Opus 5.5 (default)${RESET}${NEWLINE}${NEWLINE}`,
      );
    });
  }

  /** A stand-in for `/mcp`: it holds the keys, so the box takes nothing, until Esc. */
  function openMcpMenu(): void {
    openDialog(MCP_MENU, (text) => {
      if (text !== '\x1b') return;
      closeDialog(MCP_MENU.length, `${DIM}  ⎿  MCP dialog dismissed${RESET}${NEWLINE}${NEWLINE}`);
    });
  }

  /** A stand-in for `/rewind`: it lists what the session holds, and restores nothing. */
  function openRewindMenu(): void {
    let selected = 0;
    const draw = () => rewindMenu(session.said(), selected, boxWidth());
    let shown = draw();
    openDialog(shown, (text) => {
      if (text === UP || text === DOWN) {
        const step = text === UP ? -1 : 1;
        selected = (selected + step + REWIND_OPTIONS.length) % REWIND_OPTIONS.length;
        write(`${up(shown.length - 1)}\r${CLEAR_DOWN}`);
        shown = draw();
        write(shown.join(NEWLINE));
        return;
      }
      const isNeverMind = selected === REWIND_OPTIONS.length - 1;
      if (text === '\x1b' || (text === '\r' && isNeverMind)) closeDialog(shown.length);
      else if (text === '\r') {
        closeDialog(
          shown.length,
          `${DIM}  ⎿  Nothing was restored (the mock’s stand-in menu)${RESET}${NEWLINE}${NEWLINE}`,
        );
      }
    });
  }

  /** What a bracketed paste puts in the box: its text, or an image path as the CLI's marker. */
  function paste(text: string): void {
    const end = text.indexOf(PASTE_END);
    const content = text
      .slice(PASTE_START.length, end < 0 ? undefined : end)
      .replace(/\r\n?/g, '\n');
    if (IMAGE_PATH.test(content.trim())) {
      images += 1;
      insert(`[Image #${images}] `);
    } else insert(content);
    const rest = end < 0 ? '' : text.slice(end + PASTE_END.length);
    if (rest) input(rest);
  }

  function insert(text: string): void {
    const printable = [...text]
      .filter((character) => character >= ' ' || character === '\n')
      .join('');
    if (printable.length === 0) return;
    update(() => {
      const current = lines.length - 1;
      const parts = printable.split('\n');
      lines[current] = (lines[current] ?? '') + (parts[0] ?? '');
      lines.push(...parts.slice(1));
    });
  }

  function handleKey(key: string): void {
    const current = lines.length - 1;
    const line = lines[current] ?? '';
    if (key === '\r') {
      const prompt = lines.join('\n');
      if (prompt.trim() === '/model') openModelDialog();
      else if (prompt.trim() === '/rewind') openRewindMenu();
      else if (prompt.trim() === '/mcp') openMcpMenu();
      else if (prompt.trim().length > 0) respond(prompt);
      return;
    }
    if (key === '\x1b\r' || key === '\n') {
      update(() => {
        lines = [...lines, ''];
      });
      return;
    }
    if (key === '\x7f' || key === '\b') {
      update(() => {
        if (line.length > 0) lines[current] = [...line].slice(0, -1).join('');
        else if (lines.length > 1) lines = lines.slice(0, -1);
      });
      return;
    }
    if (key === '\x03') {
      if (lines.some((text) => text.length > 0)) {
        update(() => {
          lines = [''];
        });
        return;
      }
      if (interruptArmed) {
        context.exit(0);
        return;
      }
      interruptArmed = true;
      update(() => {}, `${DIM}Press Ctrl-C again to exit${RESET}`);
      context.schedule(2000, () => {
        interruptArmed = false;
        if (!busy && !disposed) update(() => {});
      });
      return;
    }
    if (key === '\x04' && lines.every((text) => text.length === 0)) {
      context.exit(0);
      return;
    }
    if (key.startsWith('\x1b')) return;
    insert(key);
  }

  function input(text: string): void {
    if (disposed) return;
    // The mode can change while Claude works; the footer shows it once the box is back.
    if (text === SHIFT_TAB) {
      session.cycle();
      return;
    }
    if (busy) {
      // Only `$.prompt.fill` writes the box while Claude answers; Enter then waits for it.
      if (text === '\r' && hasText()) isEnterDue = true;
      return;
    }
    if (dialog) {
      dialog.key(text);
      return;
    }
    if (text.startsWith(PASTE_START)) {
      paste(text);
      return;
    }
    // Pasted text arrives in one chunk; escape sequences stay whole.
    if (text.startsWith('\x1b') || text.length === 1) {
      handleKey(text);
      return;
    }
    const pasted = text.replace(/\r\n?/g, '\n');
    if (!pasted.includes('\x1b') && !hasControl(pasted)) {
      handleKey(pasted);
      return;
    }
    for (const character of text) handleKey(character);
  }

  function hasText(): boolean {
    return lines.some((line) => line.trim().length > 0);
  }

  /** `$.prompt.fill`: what the box holds is replaced, or the text goes after it. */
  function fill(text: string, mode: 'replace' | 'append'): MockFillOutcome {
    if (disposed) return 'no_composer';
    if (dialog) return 'dialog';
    if (mode === 'replace' && hasText()) return 'draft';
    const change = () => {
      const parts = text.replace(/\r\n?/g, '\n').split('\n');
      if (mode === 'replace') {
        lines = parts;
        images = 0;
        return;
      }
      const last = lines.length - 1;
      lines[last] = (lines[last] ?? '') + (parts[0] ?? '');
      lines.push(...parts.slice(1));
    };
    // While Claude answers the box is not drawn; it shows the text once it is back.
    if (busy || !boxDrawn) change();
    else update(change);
    return 'filled';
  }

  const stopListening = session.onModeChange(() => {
    if (!busy && !dialog && boxDrawn && !disposed) update(() => {});
  });
  const stopComposing = session.attachComposer({ fill });

  return {
    start() {
      if (failure !== null) {
        write(`${failure}${NEWLINE}`);
        context.exit(1);
        return;
      }
      write(welcomeScreen(context, boxWidth()));
      drawBox();
    },
    input,
    resize() {
      if (!busy && !dialog && boxDrawn) update(() => {});
    },
    dispose() {
      disposed = true;
      stopListening();
      stopComposing();
    },
  };
}
