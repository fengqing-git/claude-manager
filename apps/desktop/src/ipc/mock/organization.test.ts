import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';
import { MockOrganization } from './organization';
import { acknowledged, asking, askingInTerminal, stopped } from './scripts/cardHarness';
import { createChatBridgeProgram } from './scripts/chatBridge';
import {
  answered,
  concluding,
  event,
  inFolder,
  openChat,
  permissionRequest,
  working,
} from './scripts/chatHarness';
import { MockWorktrees } from './worktrees';

const DENIED =
  'Blocked by your organization’s security policy: cargo may not download packages on this account.';
const ASKED = 'Your organization’s security policy needs this confirmed in the terminal.';

const HELLO = {
  type: 'hello',
  protocol: 2,
  cli: '2.1.325',
  model: 'claude-opus-5-5',
  effort: 'xhigh',
  session: expect.any(String),
  plugin: '0.1.6',
  baseRef: 'fresh',
};

/** The organization's `companyAnnouncements`, which the plugin reads right after its hello. */
const ANNOUNCED = {
  type: 'event',
  event: {
    kind: 'company_announcements',
    texts: [expect.stringContaining('公司 AI 使用規範')],
    isFromOrganization: true,
  },
};

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

/** What the bridge of a new chat tab says became of the account's plugin directory. */
async function marketplaceOf(instance: string = ids.work) {
  const { started } = await openChat(connection, instance);
  return (started[0] as { marketplace?: string }).marketplace;
}

describe('the mock’s plugin directory', () => {
  it('is installed by an account’s first chat tab and found current by its later ones', async () => {
    expect(await marketplaceOf()).toBe('installed');
    expect(await marketplaceOf()).toBe('current');
    expect(await marketplaceOf(ids.personal)).toBe('installed');
    expect(await marketplaceOf(ids.personal)).toBe('current');
  });

  it('is found changed and reinstalled by the next tab only, when asked to', async () => {
    await marketplaceOf();
    connection.scenarios.repairNextMarketplace();
    expect(await marketplaceOf()).toBe('repaired');
    expect(await marketplaceOf()).toBe('current');
  });
});

describe('the mock’s organization whose administrator has not set the plugin up', () => {
  beforeEach(() => connection.scenarios.organization('userTier'));

  it('loads the plugin in the user tier of a managed session', async () => {
    const { started } = await openChat(connection);
    expect(started).toEqual([
      {
        type: 'ready',
        pluginDir: '/mock/plugin',
        rendezvous: '/mock/rendezvous-1.json',
        cli: '2.1.325',
        marketplace: 'installed',
      },
      { ...HELLO, tier: 'user', managed: true },
      inFolder(),
      ANNOUNCED,
    ]);
  });

  it('asks a question in the terminal: the view sees the call start, and hears of it later', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '問我一個問題' });
    expect(await chat.take(1499)).toEqual(askingInTerminal('question', 1, '問我一個問題'));
    expect(await chat.take(1)).toEqual([
      event({ kind: 'attention', reason: 'question', message: '要先修哪個部分？', skipped: true }),
    ]);
    expect(await chat.take(60_000)).toEqual([]);

    connection.scenarios.answerInTerminal();
    expect(await chat.take()).toEqual(acknowledged(1, 'question'));
    connection.scenarios.answerInTerminal();
    expect(await chat.take(60_000)).toEqual([]);
  });

  it('proposes a plan in the terminal, approved soon after the terminal is shown', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '先提出計畫' });
    expect(await chat.take(1500)).toEqual([
      ...askingInTerminal('plan', 1, '先提出計畫'),
      event({ kind: 'attention', reason: 'plan', message: '', skipped: true }),
    ]);

    chat.send({ type: 'view', view: 'terminal' });
    expect(await chat.take(1199)).toEqual([]);
    expect(await chat.take(1)).toEqual(acknowledged(1, 'plan'));
  });

  it('asks for permission in the terminal, and runs the command once allowed there', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '登入失敗' });
    expect(await chat.take(1999)).toEqual(working(1, '登入失敗'));
    expect(await chat.take(1)).toEqual([
      event({
        kind: 'attention',
        reason: 'permission',
        message: 'Claude needs your permission to use Bash',
        skipped: true,
      }),
    ]);
    // The view was never asked, so it has nothing to answer.
    chat.send({ type: 'answer', id: '1', decision: 'allow' });
    expect(await chat.take(60_000)).toEqual([]);

    connection.scenarios.answerInTerminal();
    expect(await chat.take(1000)).toEqual(concluding(1));
  });

  it('says nothing of a prompt the person answers in the terminal before the plugin notices', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'view', view: 'terminal' });
    chat.send({ type: 'submit', text: '問我一個問題' });
    expect(await chat.take(1199)).toEqual(askingInTerminal('question', 1, '問我一個問題'));
    expect(await chat.take(1)).toEqual(acknowledged(1, 'question'));
    expect(await chat.take(60_000)).toEqual([]);
  });

  it('ends a turn that waits in the terminal when the person stops it', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '問我一個問題' });
    await chat.take(1500);

    chat.send({ type: 'abort' });
    expect(await chat.take()).toEqual(stopped(1));
    connection.scenarios.answerInTerminal();
    chat.send({ type: 'view', view: 'terminal' });
    expect(await chat.take(60_000)).toEqual([]);
  });

  it('answers every tab that waits in its terminal', async () => {
    const work = await openChat(connection);
    const personal = await openChat(connection, ids.personal);
    work.send({ type: 'submit', text: '問我一個問題' });
    personal.send({ type: 'submit', text: '先提出計畫' });
    await work.take(1500);
    await personal.take();

    connection.scenarios.answerInTerminal();
    expect(await work.take()).toEqual(acknowledged(1, 'question'));
    expect(await personal.take()).toEqual(acknowledged(1, 'plan'));
  });

  it('forgets what a closed tab was waiting for', () => {
    const organization = new MockOrganization();
    organization.mode = 'userTier';
    const written: string[] = [];
    const program = createChatBridgeProgram(
      {
        write: (text) => written.push(text),
        exit: () => {},
        schedule: (milliseconds, task) => void setTimeout(task, milliseconds),
        columns: () => 80,
        cwd: '/work',
        account: { name: 'Work', command: 'claude1', email: null, proxyName: null, exitIp: null },
      },
      organization,
      new MockWorktrees(),
    );
    const line = (command: object) => `${JSON.stringify(command)}\n`;
    program.input(line({ type: 'init' }) + line({ type: 'submit', text: '問我一個問題' }));
    program.dispose();
    written.length = 0;

    organization.answerInTerminal();
    expect(written).toEqual([]);
  });

  it('leaves a tab opened earlier as it was', async () => {
    connection.scenarios.organization('none');
    const earlier = await openChat(connection);
    connection.scenarios.organization('userTier');
    const later = await openChat(connection);
    expect(earlier.started[1]).toEqual({ ...HELLO, tier: 'user', managed: false });
    expect(later.started[1]).toEqual({ ...HELLO, tier: 'user', managed: true });

    earlier.send({ type: 'submit', text: '登入失敗' });
    expect(await earlier.take(60_000)).toEqual([...working(1, '登入失敗'), permissionRequest(1)]);
  });
});

describe('the mock’s organization that enabled the plugin', () => {
  beforeEach(() => connection.scenarios.organization('seated'));

  it('seats the plugin itself, ahead of its security plugin', async () => {
    const { started } = await openChat(connection);
    expect(started).toEqual([
      {
        type: 'ready',
        pluginDir: null,
        rendezvous: '/mock/rendezvous-1.json',
        cli: '2.1.325',
        marketplace: 'current',
      },
      { ...HELLO, tier: 'prepend', managed: true },
      inFolder(),
      ANNOUNCED,
    ]);
  });

  it('reports a changed directory as repaired here too', async () => {
    connection.scenarios.repairNextMarketplace();
    expect(await marketplaceOf()).toBe('repaired');
    expect(await marketplaceOf()).toBe('current');
  });

  it('lets the view answer a permission request as before', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '登入失敗' });
    expect(await chat.take(60_000)).toEqual([...working(1, '登入失敗'), permissionRequest(1)]);
    chat.send({ type: 'answer', id: '1', decision: 'allow' });
    expect(await chat.take(1000)).toEqual([answered('1', 'allow'), ...concluding(1)]);
  });

  it('overrules a permission the person allowed, and leaves their own refusal alone', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '這個指令會被組織拒絕' });
    expect(await chat.take(1000)).toEqual([
      ...working(1, '這個指令會被組織拒絕'),
      permissionRequest(1),
    ]);
    chat.send({ type: 'answer', id: '1', decision: 'allow' });
    expect(await chat.take(1000)).toEqual([
      answered('1', 'allow'),
      event({ kind: 'permission_settled', id: '1', outcome: 'denied', reason: DENIED }),
      ...concluding(1, DENIED),
    ]);

    chat.send({ type: 'submit', text: '拒絕' });
    await chat.take(1000);
    chat.send({ type: 'answer', id: '2', decision: 'deny', message: '先不要跑' });
    expect(await chat.take(1000)).toEqual([answered('2', 'deny'), ...concluding(2, '先不要跑')]);
  });

  it('sends an answered question back to the terminal to be confirmed', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '這個要再確認' });
    expect(await chat.take(1000)).toEqual(asking('question', 1, '這個要再確認'));

    chat.send({
      type: 'answer',
      id: '1',
      decision: 'allow',
      answers: { '要先修哪個部分？': '登入' },
    });
    expect(await chat.take(60_000)).toEqual([
      answered('1', 'allow'),
      event({ kind: 'permission_settled', id: '1', outcome: 'ask', reason: ASKED }),
      event({ kind: 'attention', reason: 'question', message: '要先修哪個部分？', skipped: false }),
    ]);

    chat.send({ type: 'view', view: 'terminal' });
    expect(await chat.take(1199)).toEqual([]);
    expect(await chat.take(1)).toEqual(acknowledged(1));
  });

  it('sends an approved plan back to the terminal when the prompt names a plan', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '計畫要再確認' });
    expect(await chat.take(1000)).toEqual(asking('plan', 1, '計畫要再確認'));

    chat.send({ type: 'answer', id: '1', decision: 'allow' });
    expect(await chat.take(60_000)).toEqual([
      answered('1', 'allow'),
      event({ kind: 'permission_settled', id: '1', outcome: 'ask', reason: ASKED }),
      event({ kind: 'attention', reason: 'plan', message: '', skipped: false }),
    ]);

    connection.scenarios.answerInTerminal();
    expect(await chat.take()).toEqual(acknowledged(1, 'plan'));
  });

  it('takes a question the person dismissed as final, and stops one that waits to be confirmed', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '確認' });
    await chat.take(1000);
    chat.send({ type: 'answer', id: '1', decision: 'deny' });
    expect(await chat.take(60_000)).toEqual([answered('1', 'deny'), ...acknowledged(1)]);

    chat.send({ type: 'submit', text: '確認' });
    await chat.take(1000);
    chat.send({ type: 'answer', id: '2', decision: 'allow' });
    await chat.take();
    chat.send({ type: 'abort' });
    expect(await chat.take(60_000)).toEqual(stopped(2));
  });
});
