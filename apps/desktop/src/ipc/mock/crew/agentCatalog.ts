import type { AgentCli } from '../../types';

const TO_XHIGH = ['low', 'medium', 'high', 'xhigh'];
const TO_MAX = [...TO_XHIGH, 'max'];
const USUAL = ['none', 'minimal', ...TO_MAX];

/** As the daemon's catalog lists them: the product's own name, then what a run of it takes. */
const CLIS: readonly AgentCli[] = [
  {
    id: 'amp',
    name: 'Amp',
    takesModel: true,
    listsModels: true,
    efforts: USUAL,
    effortNeedsModel: true,
  },
  { id: 'cline', name: 'Cline', efforts: ['none', ...TO_XHIGH] },
  { id: 'codebuddy', name: 'CodeBuddy Code', takesModel: true, efforts: ['minimal', ...TO_MAX] },
  { id: 'crush', name: 'Crush', takesModel: true, listsModels: true, efforts: USUAL },
  { id: 'cursor', name: 'Cursor CLI' },
  {
    id: 'deepseek-harness',
    name: 'DeepSeek Harness',
    takesModel: true,
    efforts: ['off', 'low', 'high', 'max'],
    effortNeedsModel: true,
  },
  {
    id: 'droid',
    name: 'Factory Droid',
    takesModel: true,
    efforts: ['none', 'off', 'minimal', ...TO_MAX],
  },
  { id: 'copilot', name: 'GitHub Copilot CLI', takesModel: true, efforts: USUAL },
  {
    id: 'goose',
    name: 'Goose',
    takesModel: true,
    efforts: ['off', 'low', 'medium', 'high', 'max'],
  },
  { id: 'hermes', name: 'Hermes Agent', takesModel: true, efforts: [...USUAL, 'ultra'] },
  { id: 'kilo', name: 'Kilo Code', takesModel: true, listsModels: true, efforts: USUAL },
  { id: 'kimi', name: 'Kimi Code', takesModel: true, efforts: TO_MAX },
  { id: 'kiro', name: 'Kiro CLI', takesModel: true, listsModels: true, efforts: TO_MAX },
  { id: 'vibe', name: 'Mistral Vibe', takesModel: true, efforts: ['off', ...TO_MAX] },
  {
    id: 'opencode',
    name: 'OpenCode',
    takesModel: true,
    listsModels: true,
    efforts: USUAL,
    effortNeedsModel: true,
  },
  {
    id: 'pi',
    name: 'Pi',
    takesModel: true,
    listsModels: true,
    efforts: ['off', 'minimal', ...TO_MAX],
  },
  {
    id: 'qoder',
    name: 'Qoder CLI',
    takesModel: true,
    listsModels: true,
    efforts: ['none', ...TO_MAX],
  },
  { id: 'qwen', name: 'Qwen Code', takesModel: true },
];

/** The agent CLIs the mock daemon offers (`team.agentCatalog`). */
export function sampleCatalog(): AgentCli[] {
  return structuredClone([...CLIS]);
}

/** One catalog CLI by id; the samples only name ids the catalog has. */
export function catalogCli(id: string): AgentCli {
  const cli = sampleCatalog().find((entry) => entry.id === id);
  if (!cli) throw new Error(`${id} is not in the sample catalog`);
  return cli;
}
