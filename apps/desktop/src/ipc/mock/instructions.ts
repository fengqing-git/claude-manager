import type { Methods } from '../methods';
import type { ClaudeInstructions, InstanceId } from '../types';
import { ids } from './fixtures';
import type { MockRuntime } from './runtime';

type Handlers = {
  [M in 'instructions.get' | 'instructions.set']: (
    params: Methods[M]['params'],
  ) => Methods[M]['result'];
};

const MAX_BYTES = 256 * 1024;
const USERS = ['mark', 'george', 'luke', 'olivia', 'henry', 'grace'];

const SAMPLE = `# 個人指示

- 一律使用台灣繁體中文回覆。
- 程式碼註解使用英文，盡量精簡。
- 修改前先說明計畫，完成後列出驗證結果。
`;

interface Stored {
  content: string;
  revision: string;
}

/** Each account's `~/.claude/CLAUDE.md`, readable only while its Linux runs, as in the daemon. */
export function instructionHandlers(runtime: MockRuntime): Handlers {
  const files = new Map<InstanceId, Stored>([
    [ids.personal, { content: SAMPLE, revision: crypto.randomUUID() }],
  ]);

  const running = (reference: string) => {
    const entry = runtime.findInstance(reference);
    if (entry.status.state.kind !== 'running') {
      runtime.fail('instance_not_running', 'The sandbox is not running', {
        account: `claude${entry.instance.slot}`,
      });
    }
    const user = USERS[(entry.instance.slot - 1) % USERS.length];
    return { id: entry.instance.id, path: `/home/${user}/.claude/CLAUDE.md` };
  };

  const view = (path: string, stored: Stored | undefined): ClaudeInstructions => ({
    path,
    content: stored?.content ?? '',
    revision: stored?.revision ?? null,
    maxBytes: MAX_BYTES,
  });

  return {
    'instructions.get': ({ instance }) => {
      const { id, path } = running(instance);
      return view(path, files.get(id));
    },
    'instructions.set': ({ instance, content, revision }) => {
      const { id, path } = running(instance);
      if (new TextEncoder().encode(content).length > MAX_BYTES) {
        runtime.fail('instructions_too_large', `${path} is too large`, { path, limit: '256 KB' });
      }
      const current = files.get(id);
      if ((current?.revision ?? null) !== revision) {
        runtime.fail('instructions_changed', `${path} changed after it was read`, { path });
      }
      const next =
        current && current.content === content
          ? current
          : { content, revision: crypto.randomUUID() };
      files.set(id, next);
      return view(path, next);
    },
  };
}
