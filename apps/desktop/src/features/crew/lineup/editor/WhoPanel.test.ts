import { describe, expect, it } from 'vitest';
import type { CrewMember, CrewWorker, HostAgent } from '@/ipc/types';
import { patchForWorker } from './WhoPanel';

const agent = (id: string, cli?: string): HostAgent => ({
  id,
  name: id,
  kind: cli ? 'cli' : 'codex',
  ...(cli ? { cli: { id: cli, name: cli } } : {}),
  program: `/opt/${id}`,
  args: [],
  concurrency: 1,
});
const agents = [agent('a1', 'opencode'), agent('a2', 'opencode'), agent('a3', 'vibe'), agent('a4')];
const worker = (id: string): CrewWorker =>
  ({ worker: { agent: id }, name: id, kind: id === 'a4' ? 'codex' : 'cli' }) as CrewWorker;
const member = { id: 'm1', name: '卡片', worker: { agent: 'a1' } } as CrewMember;

describe('handing a card to someone else', () => {
  const clears = (from: string, to: string) =>
    'model' in patchForWorker(member, worker(from), worker(to), agents);

  it('keeps the model and effort between two of the same agent CLI alone', () => {
    expect(clears('a1', 'a2')).toBe(false);
    expect(clears('a1', 'a3')).toBe(true);
    expect(clears('a1', 'a4')).toBe(true);
    expect(patchForWorker(member, null, worker('a2'), agents)).toMatchObject({
      worker: { agent: 'a2' },
      model: undefined,
      effort: undefined,
      tier: undefined,
    });
  });
});
