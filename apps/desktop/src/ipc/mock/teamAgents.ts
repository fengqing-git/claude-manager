import type { Methods } from '../methods';
import type { AgentOptions, HostAgent, HostAgentKind } from '../types';
import type { MockRuntime } from './runtime';
import { sampleCatalog } from './teamCatalog';
import { restsOf } from './teamRests';
import { sampleAgentOptions, sampleAgents, sampleDetected } from './teamSamples';

/** What the daemon accepts as each kind's reasoning effort. */
const EFFORTS: Readonly<Record<HostAgentKind, readonly string[]>> = {
  claude_code: ['low', 'medium', 'high', 'xhigh', 'max'],
  codex: ['minimal', 'low', 'medium', 'high', 'xhigh', 'max', 'ultra'],
  gemini: [],
  antigravity: ['low', 'medium', 'high', 'xhigh', 'max'],
  custom: [],
  cli: [],
};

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

  has(id: string): boolean {
    return this.agents.some((agent) => agent.id === id);
  }

  kindOf(id: string): HostAgentKind | undefined {
    return this.agents.find((agent) => agent.id === id)?.kind;
  }

  /** What `team.agentOptions` reads from a registered agent's program. */
  optionsOf(id: string): AgentOptions | undefined {
    const agent = this.agents.find((one) => one.id === id);
    return agent && sampleAgentOptions(agent.kind, agent.program);
  }

  handlers(isBusy: (agent: string) => boolean): Handlers {
    const emit = () =>
      this.runtime.emit({ event: 'team.agents', data: structuredClone(this.agents) });
    const find = (id: string) =>
      this.agents.find((agent) => agent.id === id) ??
      this.runtime.fail('not_found', `agent ${id} was not found`, { reference: id });
    const check = (
      kind: HostAgentKind,
      fields: { name: string; program: string; effort: string | null; concurrency: number },
    ) => {
      if (!fields.name.trim()) this.runtime.fail('invalid_request', 'the name is empty');
      if (!ABSOLUTE.test(fields.program)) {
        this.runtime.fail('invalid_request', 'the program path must be absolute');
      }
      if (fields.effort !== null && !EFFORTS[kind].includes(fields.effort)) {
        this.runtime.fail('invalid_request', `${kind} does not take the effort ${fields.effort}`);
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
        check(params.kind, params);
        const cli = sampleCatalog().find((entry) => entry.id === params.cli);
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
        };
        this.agents = [...this.agents, agent];
        emit();
        return structuredClone(agent);
      },
      'team.updateAgent': ({ agent: id, ...fields }) => {
        const agent = find(id);
        check(agent.kind, fields);
        Object.assign(agent, {
          name: fields.name.trim(),
          program: fields.program,
          args: agent.kind === 'custom' ? fields.args : [],
          model: fields.model ?? undefined,
          effort: fields.effort ?? undefined,
          concurrency: fields.concurrency,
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
      'team.agentOptions': ({ kind, program }) => sampleAgentOptions(kind, program),
      'team.checkAgent': ({ agent: id }) => {
        const agent = find(id);
        // A check that finds no problem ends its usage-limit or failed-start rest.
        if (!agent.problem) restsOf(this.runtime).end({ agent: id });
        emit();
        return structuredClone(agent);
      },
    };
  }
}
