import { AGY } from '@/features/agyAccount/agyModel';
import type { DaemonClient } from '@/ipc/client';
import type { ClaudeInstructions, InstanceId, Provider, SetClaudeInstructions } from '@/ipc/types';

interface InstructionFile {
  /** Where it is in the home folder of the account's Linux. */
  place: string;
  read(client: DaemonClient, instance: InstanceId): Promise<ClaudeInstructions>;
  save(client: DaemonClient, change: SetClaudeInstructions): Promise<ClaudeInstructions>;
  /** What to know of the projects' own files. */
  note:
    | 'accountSettings.personalization.codex.inProjects'
    | 'accountSettings.personalization.antigravity.inProjects'
    | null;
}

/** What each agent is told in all conversations of an account. */
export const INSTRUCTION_FILES: Record<Provider, InstructionFile> = {
  claude: {
    place: '/.claude/CLAUDE.md',
    read: (client, instance) => client.call('instructions.get', { instance }),
    save: (client, change) => client.call('instructions.set', change),
    note: null,
  },
  codex: {
    place: '/.codex/AGENTS.md',
    read: (client, instance) => client.call('codex.instructions', { instance }),
    save: (client, change) => client.call('codex.saveInstructions', change),
    note: 'accountSettings.personalization.codex.inProjects',
  },
  antigravity: {
    place: '/.gemini/GEMINI.md',
    read: (client, instance) => client.call('provider.instructions', { instance, provider: AGY }),
    save: (client, change) =>
      client.call('provider.saveInstructions', { ...change, provider: AGY }),
    note: 'accountSettings.personalization.antigravity.inProjects',
  },
};
