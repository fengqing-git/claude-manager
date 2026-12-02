import type { AgentCli } from '../../types';

/** As the daemon's catalog lists them: id, then the product's own name. */
const ENTRIES: readonly (readonly [string, string])[] = [
  ['amp', 'Amp'],
  ['cline', 'Cline'],
  ['codebuddy', 'CodeBuddy Code'],
  ['crush', 'Crush'],
  ['cursor', 'Cursor CLI'],
  ['deepseek-harness', 'DeepSeek Harness'],
  ['droid', 'Factory Droid'],
  ['copilot', 'GitHub Copilot CLI'],
  ['goose', 'Goose'],
  ['hermes', 'Hermes Agent'],
  ['kilo', 'Kilo Code'],
  ['kimi', 'Kimi Code'],
  ['kiro', 'Kiro CLI'],
  ['vibe', 'Mistral Vibe'],
  ['opencode', 'OpenCode'],
  ['pi', 'Pi'],
  ['qoder', 'Qoder CLI'],
  ['qwen', 'Qwen Code'],
];

/** The agent CLIs the mock daemon offers (`team.agentCatalog`). */
export function sampleCatalog(): AgentCli[] {
  return ENTRIES.map(([id, name]) => ({ id, name }));
}

/** One catalog CLI by id; the samples only name ids the catalog has. */
export function catalogCli(id: string): AgentCli {
  const cli = sampleCatalog().find((entry) => entry.id === id);
  if (!cli) throw new Error(`${id} is not in the sample catalog`);
  return cli;
}
