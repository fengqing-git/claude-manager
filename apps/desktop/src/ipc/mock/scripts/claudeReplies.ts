// The canned text of the scripted Claude Code session: its welcome screen, its answers to typed
// prompts and the few slash commands it knows. Program output, not interface copy.
import { tildePath } from '@/lib/paths';
import { BOLD, CLAUDE, DIM, fitTail, GRAY, GREEN, hasCjk, pad, RESET } from './ansi';
import type { ProgramContext } from './program';

const NEWLINE = '\r\n';

/** Lines printed together. */
export type Block = string[];

export function welcomeScreen(context: ProgramContext, boxWidth: number): string {
  const width = Math.min(boxWidth, 58);
  const inner = width - 2;
  const row = (text: string, style = '') =>
    `${GRAY}│${RESET} ${style}${pad(text, inner - 2)}${RESET} ${GRAY}│${RESET}${NEWLINE}`;
  return [
    `${GRAY}╭${'─'.repeat(inner)}╮${RESET}${NEWLINE}`,
    `${GRAY}│${RESET} ${CLAUDE}✻${RESET} ${BOLD}${pad('Welcome to Claude Code!', inner - 4)}${RESET} ${GRAY}│${RESET}${NEWLINE}`,
    row(''),
    row('  /help for help, /status for your current setup', DIM),
    row(''),
    row(`  cwd: ${fitTail(context.cwd, inner - 9)}`, DIM),
    `${GRAY}╰${'─'.repeat(inner)}╯${RESET}${NEWLINE}`,
    NEWLINE,
    ` ${DIM}Tips for getting started:${RESET}${NEWLINE}${NEWLINE}`,
    ` ${DIM}1. Ask Claude to explain this codebase${RESET}${NEWLINE}`,
    ` ${DIM}2. Use Claude to help with file analysis, editing, bash commands and git${RESET}${NEWLINE}`,
    ` ${DIM}3. Be as specific as you would with another engineer for the best results${RESET}${NEWLINE}`,
    NEWLINE,
  ].join('');
}

/** The canned answer to a prompt typed at the terminal. */
export function answerFor(context: ProgramContext, prompt: string): Block[] {
  const chinese = hasCjk(prompt);
  const { account } = context;
  if (/\b(ip|proxy)\b|代理|網路|連線/i.test(prompt)) {
    const ip = account.exitIp ?? '203.0.113.7';
    const proxy = account.proxyName ?? 'proxy';
    return [
      [
        `${GREEN}⏺${RESET} ${BOLD}Bash${RESET}(curl -s https://ifconfig.me)`,
        `  ${DIM}⎿  ${ip}${RESET}`,
      ],
      chinese
        ? [`⏺ 這個帳號對外的 IP 是 ${ip}。所有連線都只會經過代理伺服器「${proxy}」，沒有其他出口。`]
        : [
            `⏺ This account reaches the internet as ${ip}. Every connection goes through the proxy “${proxy}” and nowhere else.`,
          ],
    ];
  }
  return chinese
    ? [
        ['⏺ 我先看看這個資料夾的結構。'],
        [
          `${GREEN}⏺${RESET} ${BOLD}List${RESET}(.)`,
          `  ${DIM}⎿  Listed 12 paths (ctrl+r to expand)${RESET}`,
        ],
        [
          '⏺ 這是一個 TypeScript 專案：程式碼在 src/，測試在 tests/，設定在 package.json。',
          '  告訴我想從哪裡開始，我就動手。',
        ],
      ]
    : [
        ['⏺ Let me look at how this folder is organized.'],
        [
          `${GREEN}⏺${RESET} ${BOLD}List${RESET}(.)`,
          `  ${DIM}⎿  Listed 12 paths (ctrl+r to expand)${RESET}`,
        ],
        [
          '⏺ This is a TypeScript project: sources live in src/, tests in tests/, settings in package.json.',
          '  Tell me where to start and I will get going.',
        ],
      ];
}

/** What a slash command the mock knows prints; null for any other. */
export function commandReply(
  context: ProgramContext,
  name: string,
): Block[] | 'clear' | 'exit' | null {
  const { account } = context;
  switch (name) {
    case '/help':
      return [
        [
          ` ${BOLD}Claude Code${RESET} ${DIM}v2.1.40${RESET}`,
          '',
          ' Commands:',
          `  ${BOLD}/clear${RESET}   ${DIM}Clear conversation history${RESET}`,
          `  ${BOLD}/help${RESET}    ${DIM}Show help${RESET}`,
          `  ${BOLD}/status${RESET}  ${DIM}Show account and connection status${RESET}`,
          `  ${BOLD}/exit${RESET}    ${DIM}Exit Claude Code${RESET}`,
        ],
      ];
    case '/status':
      return [
        [
          ` ${BOLD}Account${RESET}   ${account.email ?? 'Not signed in'}`,
          ` ${BOLD}Command${RESET}   ${account.command} ${DIM}(${account.name})${RESET}`,
          ` ${BOLD}Folder${RESET}    ${tildePath(context.cwd)}`,
          ` ${BOLD}Proxy${RESET}     ${account.proxyName ?? '—'} ${DIM}→ ${account.exitIp ?? '—'}${RESET}`,
        ],
      ];
    case '/clear':
      return 'clear';
    case '/exit':
    case '/quit':
      return 'exit';
    default:
      return null;
  }
}
