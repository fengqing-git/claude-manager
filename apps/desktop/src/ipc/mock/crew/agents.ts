import { isEffort } from '@/features/claudeChat/modelCatalog';
import { isCliModel } from '@/features/crew/model/cliModel';
import type { Methods } from '../../methods';
import type { AgentCli, HostAgent, HostAgentKind } from '../../types';
import type { MockRuntime } from '../runtime';
import { sampleCatalog } from './agentCatalog';
import { sampleAgentOptions, sampleAgents, sampleDetected } from './agentSamples';

/**
 * What the daemon accepts as each kind's reasoning effort; Claude Code's are its own to say, a
 * catalog CLI's stand in its entry.
 */
const EFFORTS: Readonly<Record<Exclude<HostAgentKind, 'claude_code' | 'cli'>, readonly string[]>> =
  {
    codex: ['minimal', 'low', 'medium', 'high', 'xhigh', 'max', 'ultra'],
    gemini: [],
    antigravity: ['low', 'medium', 'high', 'xhigh', 'max'],
    custom: [],
  };

function accepts(kind: HostAgentKind, cli: AgentCli | undefined, effort: string): boolean {
  if (kind === 'claude_code') return isEffort(effort);
  if (kind !== 'cli') return EFFORTS[kind].includes(effort);
  return cli?.efforts?.includes(effort) ?? false;
}

type AgentMethod =
  | 'team.agents'
  | 'team.detectAgents'
  | 'team.agentCatalog'
  | 'team.addAgent'
  | 'team.updateAgent'
  | 'team.removeAgent'
  | 'team.checkAgent'
  | 'team.agentOptions';
type Handlers = {
  [M in AgentMethod]: (params: Methods[M]['params']) => Methods[M]['result'];
};

const ABSOLUTE = /^(?:\/|[A-Za-z]:\\)/;

/** Agents on this computer, as the daemon keeps them. */
export class MockAgents {
  private agents: HostAgent[] = sampleAgents();
  private next = 3;

  constructor(private readonly runtime: MockRuntime) {}

  handlers(isBusy: (agent: string) => boolean): Handlers {
    const emit = () =>
      this.runtime.emit({ event: 'team.agents', data: structuredClone(this.agents) });
    const find = (id: string) =>
      this.agents.find((agent) => agent.id === id) ??
      this.runtime.fail('not_found', `agent ${id} was not found`, { reference: id });
    const check = (
      kind: HostAgentKind,
      cli: AgentCli | undefined,
      fields: {
        name: string;
        program: string;
        model: string | null;
        effort: string | null;
        concurrency: number;
      },
    ) => {
      if (!fields.name.trim()) this.runtime.fail('invalid_request', 'the name is empty');
      if (!ABSOLUTE.test(fields.program)) {
        this.runtime.fail('invalid_request', 'the program path must be absolute');
      }
      if (cli && fields.model !== null && !(cli.takesModel && isCliModel(fields.model))) {
        this.runtime.fail('invalid_request', `${cli.name} does not take the model`);
      }
      if (fields.effort !== null && !accepts(kind, cli, fields.effort)) {
        this.runtime.fail('invalid_request', `${kind} does not take the effort ${fields.effort}`);
      }
      if (cli?.effortNeedsModel && fields.effort !== null && fields.model === null) {
        this.runtime.fail('invalid_request', `${cli.name} takes an effort only with a model`);
      }
      if (!Number.isInteger(fields.concurrency) || fields.concurrency < 1) {
        this.runtime.fail('invalid_request', 'concurrency must be at least 1');
      }
    };
    return {
      'team.agents': () => structuredClone(this.agents),
      'team.detectAgents': () => sampleDetected(),
      'team.agentCatalog': () => sampleCatalog(),
      'team.addAgent': (params) => {
        const cli = sampleCatalog().find((entry) => entry.id === params.cli);
        check(params.kind, cli, params);
        if ((params.kind === 'cli') !== (cli !== undefined)) {
          this.runtime.fail('invalid_request', 'only a cli agent names a known CLI');
        }
        const agent: HostAgent = {
          id: `a${this.next++}xx`,
          name: params.name.trim(),
          kind: params.kind,
          ...(cli ? { cli } : {}),
          program: params.program,
          args: params.kind === 'custom' ? params.args : [],
          ...(params.model ? { model: params.model } : {}),
          ...(params.effort ? { effort: params.effort } : {}),
          concurrency: params.concurrency,
          version: sampleDetected().find((found) => found.program === params.program)?.version,
          ...(params.kind === 'codex' && params.codexHome ? { codexHome: params.codexHome } : {}),
        };
        this.agents = [...this.agents, agent];
        emit();
        return structuredClone(agent);
      },
      'team.updateAgent': ({ agent: id, ...fields }) => {
        const agent = find(id);
        check(agent.kind, agent.cli, fields);
        Object.assign(agent, {
          name: fields.name.trim(),
          program: fields.program,
          args: agent.kind === 'custom' ? fields.args : [],
          model: fields.model ?? undefined,
          effort: fields.effort ?? undefined,
          concurrency: fields.concurrency,
          codexHome: agent.kind === 'codex' ? (fields.codexHome ?? undefined) : undefined,
        });
        emit();
        return structuredClone(agent);
      },
      'team.removeAgent': ({ agent: id }) => {
        find(id);
        if (isBusy(id)) this.runtime.fail('busy', 'a task of this agent is still running');
        this.agents = this.agents.filter((agent) => agent.id !== id);
        emit();
        return null;
      },
      'team.agentOptions': ({ kind, cli, program }) => sampleAgentOptions(kind, program, cli),
      'team.checkAgent': ({ agent: id }) => {
        const agent = find(id);
        emit();
        return structuredClone(agent);
      },
    };
  }
}
