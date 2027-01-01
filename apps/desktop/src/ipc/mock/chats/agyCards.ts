// What waits on the person in the preview's conversations with Antigravity, and what the daemon
// says on each card, a line at a time in its own Chinese and by a code with its values
// (`cm-chat`'s `agy/approval.rs`).
import { type CodexCall, edited, ran, type SaidLine, TESTED } from './codexCards';

const TEST = 'npm test -- --run src/auth';
const ALWAYS = '选「这次对话都允许」以后，';

/** What the model says the call is for. */
const own = (text: string): SaidLine => ({ text });

const sameCommand: SaidLine = {
  code: 'agy_card_session_command',
  params: {},
  text: `${ALWAYS}一模一样的命令不再问。`,
};

const below = (code: string, verb: string, folder: string): SaidLine => ({
  code,
  params: { folder },
  text: `${ALWAYS}${verb} ${folder} 里的文件不再问。`,
});

const editsBelow = (folder: string) => below('agy_card_session_edits', '改', folder);

/** A yes for the rest of the conversation holds for `grant`, where the card offers one. */
function asked(call: CodexCall, grant: string | undefined, ...lines: SaidLine[]): CodexCall {
  const detail = call.asks?.detail ?? call.target;
  return { ...call, asks: { detail, lines, ...(grant ? { grant } : {}) } };
}

export const agyTest: CodexCall = asked(
  ran(TEST, TESTED),
  TEST,
  own('跑一次測試，確認改好了。'),
  sameCommand,
);

export const agyServer: CodexCall = asked(
  ran('npm run dev', '  ➜  Local:   http://localhost:5173/\n'),
  'npm run dev',
  { code: 'agy_card_daemon', params: {}, text: '会一直在背景里跑。' },
  sameCommand,
);

/** Nothing in it says how far a yes would go, so none for the rest of the conversation is offered. */
export const agySubagentAsks: CodexCall = asked(
  ran('rm -r build', ''),
  undefined,
  {
    code: 'agy_card_subagent',
    params: { agent: 'research' },
    text: '子代理「research」要做這件事。',
  },
  own('先清掉舊的產物。'),
);

export const agyEdited = (folder: string): CodexCall =>
  asked(edited(folder), `edit ${folder}`, editsBelow(folder));

export function agyOverwritten(folder: string): CodexCall {
  const path = `${folder}/README.md`;
  const lines = ['# App', '', 'Signs in before the token ends.'];
  return asked(
    {
      name: 'Write',
      category: 'edit',
      target: 'README.md',
      input: { file_path: path, content: `${lines.join('\n')}\n` },
      output: '',
      fileChange: { path, added: 3, removed: 12, isCreated: false },
      asks: { detail: [path, ...lines.map((line) => `+${line}`)].join('\n') },
    },
    `edit ${folder}`,
    { code: 'agy_card_overwrites', params: {}, text: '会盖掉这个文件原来的内容。' },
    editsBelow(folder),
  );
}

export function agyReadElsewhere(folder: string): CodexCall {
  const parent = folder.slice(0, folder.lastIndexOf('/'));
  const path = `${parent}/shared/tokens.md`;
  return asked(
    {
      name: 'Read',
      category: 'read',
      target: 'tokens.md',
      input: { file_path: path },
      output: '# Tokens\n',
    },
    `read ${parent}/shared`,
    below('agy_card_session_reads', '读', `${parent}/shared`),
  );
}

export const agyIssue: CodexCall = asked(
  {
    name: 'mcp__github__get_issue',
    category: 'other',
    target: 'get_issue',
    input: { owner: 'example', repo: 'app', issue_number: 128 },
    output: '#128 登入後過一陣子就被登出',
  },
  'mcp__github__get_issue',
  {
    code: 'agy_card_session_tool',
    params: { tool: 'mcp__github__get_issue' },
    text: `${ALWAYS}mcp__github__get_issue 不再问。`,
  },
);
