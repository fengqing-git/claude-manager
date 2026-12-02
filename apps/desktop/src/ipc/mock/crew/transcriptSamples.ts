// What an agent's task holds in the preview: who asked for what, its plan, the calls it made and
// what they gave back, and its words.
import type { CrewTask, TeamJobItem } from '../../types';

export function agentTranscript(task: CrewTask): TeamJobItem[] {
  return [
    { kind: 'message', from: 'leader', text: `${task.title}。做完跑測試並回報。`, images: [] },
    { kind: 'started', model: 'gpt-5.5-codex' },
    { kind: 'thinking', text: '先看現有的登入流程與測試，再決定改哪裡。' },
    { kind: 'text', text: '我先看現有的程式與測試，再動手。', group: 'g1' },
    {
      kind: 'todos',
      items: [
        { content: '讀現有的程式與測試', status: 'completed' },
        task.state === 'done'
          ? { content: '改權杖更新', status: 'completed' }
          : { content: '改權杖更新', status: 'in_progress', activeForm: '正在改權杖更新' },
        { content: '補測試', status: task.state === 'done' ? 'completed' : 'pending' },
      ],
    },
    {
      kind: 'tool',
      id: 'c1',
      name: 'Bash',
      input: { command: 'rg -n "refresh_token" crates/auth' },
    },
    {
      kind: 'toolResult',
      id: 'c1',
      output: 'crates/auth/src/session.rs:41:    refresh_token: SecretString,',
      isError: false,
    },
    {
      kind: 'tool',
      id: 'c2',
      name: 'Edit',
      input: {
        changes: [
          { path: 'crates/auth/src/session.rs', kind: 'update' },
          { path: 'crates/auth/tests/session.rs', kind: 'add' },
        ],
      },
    },
    { kind: 'toolResult', id: 'c2', output: '', isError: false },
    { kind: 'tool', id: 'a1', name: 'Task', input: { description: '找出呼叫權杖更新的地方' } },
    { kind: 'tool', id: 's1', name: 'Grep', input: { pattern: 'refresh\\(' }, parent: 'a1' },
    { kind: 'toolResult', id: 's1', output: '3 個檔案', isError: false },
    {
      kind: 'toolResult',
      id: 'a1',
      output: '只有 `session.rs` 與 `client.rs` 呼叫。',
      isError: false,
    },
    { kind: 'tool', id: 'c3', name: 'Bash', input: { command: 'cargo test -p auth' } },
    {
      kind: 'toolResult',
      id: 'c3',
      output: 'test result: FAILED. 11 passed; 1 failed',
      isError: true,
    },
    { kind: 'text', text: '有一項測試假設權杖不會過期，我一併改掉。', group: 'g2' },
    { kind: 'message', from: 'user', text: '錯誤訊息也順便看一下。', images: [], id: 'm1' },
    { kind: 'delivery', id: 'm1', state: 'delivered' },
    ...(task.state === 'done'
      ? [
          {
            kind: 'finished' as const,
            isError: false,
            text: task.summary ?? '做好了，測試通過。',
            durationMs: 14 * 60_000,
          },
        ]
      : []),
  ];
}
