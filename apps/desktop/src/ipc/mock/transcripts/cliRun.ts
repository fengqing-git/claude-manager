// Goose rewriting the README's setup steps for Work (tg0s5): a catalog CLI whose transcript is
// only the lines it prints, colors and warnings included. It reads no messages mid-run.
import type { TeamJob } from '../../types';
import { BOLD, CYAN, DIM, GRAY, GREEN, RESET, YELLOW } from '../scripts/ansi';
import { fromLeader, type JobTranscript, out, Script, started } from './kit';

const TASK =
  '整理 README 的安裝步驟：照實際的指令順序重寫，補上 Node 與 pnpm 的版本需求，拿掉已經不用的 `yarn` 說明。改完 commit。';

const RULE = `${GRAY}${'─'.repeat(3)}${RESET}`;
const tool = (name: string) =>
  `\n${RULE} ${BOLD}${CYAN}${name}${RESET} ${GRAY}| developer${RESET} ${RULE}`;

export const CLI_SUMMARY =
  'README 的安裝步驟照實際順序重寫，補上 Node 22 與 pnpm 10 的需求，拿掉 yarn 的說明，已 commit。';

export function cliTranscript(job: TeamJob): JobTranscript {
  const w = job.worktree;
  const s = new Script(`${job.id}-r1`);
  const say = (wait: number, text: string) => s.at(wait, out(text));
  const warn = (wait: number, text: string) => s.at(wait, out(text, 'stderr'));

  s.at(0, started(), fromLeader(TASK));
  say(
    400,
    `${BOLD}starting session${RESET} ${GRAY}| provider: anthropic model: claude-sonnet-4-5${RESET}`,
  );
  say(200, `${GRAY}    logging to ~/.local/share/goose/sessions/20261117_101502.jsonl${RESET}`);
  say(200, `${GRAY}    working directory: ${w}${RESET}`);
  say(1600, '\n我先看看 README 現在寫了什麼，再對照 package.json 裡實際的指令。');
  say(900, `${tool('text_editor')}\n${DIM}path:${RESET} README.md\n${DIM}command:${RESET} view`);
  say(700, `${GRAY}# app\n\n## Setup\n\n    yarn\n    yarn dev\n\n(78 more lines)${RESET}`);
  say(
    1500,
    `${tool('shell')}\n${DIM}command:${RESET} cat package.json | jq '.engines, .packageManager, .scripts'`,
  );
  say(
    900,
    `{\n  ${CYAN}"node"${RESET}: ${GREEN}">=22"${RESET}\n}\n${GREEN}"pnpm@10.18.1"${RESET}\n{\n  ${CYAN}"dev"${RESET}: ${GREEN}"vite"${RESET},\n  ${CYAN}"build"${RESET}: ${GREEN}"tsc -b && vite build"${RESET},\n  ${CYAN}"db:migrate"${RESET}: ${GREEN}"prisma migrate dev"${RESET}\n}`,
  );
  warn(
    600,
    `${YELLOW}warning:${RESET} README.md mentions \`yarn\` 4 times, but the lockfile is pnpm-lock.yaml`,
  );
  say(
    1800,
    '\nREADME 還在用 yarn，但專案已經換成 pnpm，而且少了資料庫遷移這一步。我照實際順序重寫安裝段落。',
  );
  s.mark();
  say(
    2200,
    `${tool('text_editor')}\n${DIM}path:${RESET} README.md\n${DIM}command:${RESET} str_replace`,
  );
  say(
    900,
    `${GREEN}✓${RESET} Replaced 1 occurrence in README.md ${GRAY}(lines 3–9 → 3–24)${RESET}`,
  );
  say(2400, `${tool('shell')}\n${DIM}command:${RESET} grep -rn "yarn" docs README.md`);
  say(1100, `docs/deploy.md:14:    yarn build\ndocs/deploy.md:15:    yarn start`);
  say(1900, '\ndocs/deploy.md 也還寫著 yarn，一併改成 pnpm。');
  say(
    2100,
    `${tool('text_editor')}\n${DIM}path:${RESET} docs/deploy.md\n${DIM}command:${RESET} str_replace`,
  );
  say(800, `${GREEN}✓${RESET} Replaced 1 occurrence in docs/deploy.md`);
  say(
    2300,
    `${tool('shell')}\n${DIM}command:${RESET} npx --yes markdownlint-cli2 README.md docs/deploy.md`,
  );
  warn(
    2600,
    `${GRAY}npm${RESET} ${YELLOW}warn${RESET} exec The following package was not found and will be installed: markdownlint-cli2@0.18.1`,
  );
  say(
    2900,
    `markdownlint-cli2 v0.18.1 (markdownlint v0.38.0)\nFinding: README.md docs/deploy.md\nLinting: 2 file(s)\nSummary: ${GREEN}0 error(s)${RESET}`,
  );
  say(
    2000,
    `${tool('shell')}\n${DIM}command:${RESET} git add README.md docs/deploy.md && git commit -m "Rewrite the setup steps for pnpm"`,
  );
  say(
    1200,
    `[cm/goose/${job.id} 51aa0e3] Rewrite the setup steps for pnpm\n 2 files changed, 31 insertions(+), 12 deletions(-)`,
  );
  say(1700, `\n${BOLD}完成。${RESET}${CLI_SUMMARY}`);
  return s.playing({ text: CLI_SUMMARY, summary: CLI_SUMMARY, durationMs: 98_000 }, 1.6);
}
