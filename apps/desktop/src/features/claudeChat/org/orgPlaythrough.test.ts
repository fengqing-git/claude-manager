// Plays the mock's organization modes through the app's own bridge session and store, with the
// tab's `claude` beside the bridge: messages are entered in its box, as the composer sends them.
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import {
  answerQuestion,
  answerRequest,
  forgetChat,
  showChatPane,
  startChatBridge,
} from '@/features/claudeChat/bridgeSession';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { sendMessage } from '@/features/claudeChat/composerSend';
import { isSeatedByOrg, needsOrgSetup } from '@/features/claudeChat/org/orgStatus';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { HOME, ids } from '@/ipc/mock/fixtures';
import { startClaude } from '@/ipc/mock/scripts/chatHarness';

/** Each tab's `claude`, which the terminal registry types into. */
const claudes = vi.hoisted(() => new Map<string, { write(text: string): void }>());

vi.mock('@/features/terminal/terminalRegistry', () => ({
  inputTerminal: (tabId: string, data: string) => claudes.get(tabId)?.write(data),
  readTerminalTail: () => '',
}));

const TAB = 'tab-org';
const CWD = `${HOME}/Developer/app`;
let connection: MockConnection;
const chat = () => {
  const found = useChatStore.getState().chats[TAB];
  if (!found) throw new Error('no chat');
  return found;
};

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  forgetChat(TAB);
  claudes.clear();
  connection.dispose();
  vi.useRealTimers();
});

async function open() {
  const args = startChatBridge(TAB, { client: connection.client, instance: ids.work }, CWD);
  await vi.advanceTimersByTimeAsync(1000);
  claudes.set(TAB, startClaude(connection, await args, ids.work, CWD));
  return args;
}

const say = (text: string) => void sendMessage(TAB, text, []);

it('plays an account whose administrator has not set the plugin up', async () => {
  connection.scenarios.organization('userTier');
  const args = await open();
  expect(args.slice(0, 2)).toEqual(['--plugin-dir', '/mock/plugin']);
  expect(chat().phase).toBe('active');
  expect(chat().org).toEqual({
    pluginVersion: expect.stringMatching(/^\d+\.\d+\.\d+$/),
    tier: 'user',
    isManaged: true,
    marketplace: 'installed',
    usesPluginDir: true,
    hasSkippedPrompt: false,
  });
  expect(needsOrgSetup(chat().org)).toBe(true);

  say('問我一個問題');
  await vi.advanceTimersByTimeAsync(1700);
  expect(chat().attention).toEqual({ reason: 'question', message: '要先修哪個部分？' });
  expect(chat().org.hasSkippedPrompt).toBe(true);
  expect(chat().isRunning).toBe(true);
  expect(chat().items.some((item) => item.kind === 'request')).toBe(false);

  showChatPane(TAB, 'terminal');
  expect(chat().attention).toBeNull();
  await vi.advanceTimersByTimeAsync(1200);
  expect(chat().isRunning).toBe(false);
  // A turn ends with its summary row; the answer is the last thing said before it.
  const said = chat().items.filter((item) => item.kind !== 'turn_summary');
  expect(said.at(-1)).toMatchObject({ kind: 'assistant', text: '好的，收到。' });

  showChatPane(TAB, 'chat');
  say('登入失敗');
  await vi.advanceTimersByTimeAsync(2200);
  expect(chat().attention).toEqual({
    reason: 'permission',
    message: 'Claude needs your permission to use Bash',
  });
  connection.scenarios.answerInTerminal();
  await vi.advanceTimersByTimeAsync(1000);
  expect(chat().attention).toBeNull();
  expect(chat().isRunning).toBe(false);
  expect(
    chat().items.find((item) => item.kind === 'tool' && item.id === 'tool-test'),
  ).toMatchObject({ state: 'done' });
});

it('plays an account whose organization enabled the plugin', async () => {
  connection.scenarios.organization('seated');
  const args = await open();
  expect(args).not.toContain('--plugin-dir');
  expect(args[0]).toBe('--settings');
  expect(chat().phase).toBe('active');
  expect(chat().org).toMatchObject({
    tier: 'prepend',
    isManaged: true,
    marketplace: 'current',
    usesPluginDir: false,
  });
  expect(isSeatedByOrg(chat().org)).toBe(true);
  expect(needsOrgSetup(chat().org)).toBe(false);

  say('拒絕');
  await vi.advanceTimersByTimeAsync(1000);
  answerRequest(TAB, 'request-1', 'allow');
  await vi.advanceTimersByTimeAsync(1000);
  expect(chat().items.find((item) => item.kind === 'request')).toMatchObject({
    state: 'allowed',
    settled: { outcome: 'denied', reason: expect.stringContaining('organization') },
  });
  expect(
    chat().items.find((item) => item.kind === 'tool' && item.id === 'tool-test'),
  ).toMatchObject({ state: 'error', output: expect.stringContaining('organization') });
  expect(chat().isRunning).toBe(false);

  say('確認');
  await vi.advanceTimersByTimeAsync(1000);
  answerQuestion(TAB, 'request-2', { '要先修哪個部分？': '登入' });
  await vi.advanceTimersByTimeAsync(10);
  expect(
    chat().items.find((item) => item.kind === 'request' && item.id === 'request-2'),
  ).toMatchObject({ state: 'allowed', settled: { outcome: 'ask' } });
  expect(chat().attention).toEqual({ reason: 'question', message: '要先修哪個部分？' });
  expect(chat().org.hasSkippedPrompt).toBe(false);
  expect(chat().isRunning).toBe(true);
  showChatPane(TAB, 'terminal');
  await vi.advanceTimersByTimeAsync(1200);
  expect(chat().isRunning).toBe(false);
});

it('plays a changed plugin directory', async () => {
  connection.scenarios.repairNextMarketplace();
  await open();
  expect(chat().org.marketplace).toBe('repaired');
  expect(needsOrgSetup(chat().org)).toBe(false);
});

it('shows the organization’s announcement as soon as the tab is a chat', async () => {
  connection.scenarios.organization('seated');
  await open();
  expect(chat().companyAnnouncements).toEqual({
    texts: [expect.stringContaining('公司 AI 使用規範')],
    isFromOrganization: true,
  });
  // Its line breaks come through as written.
  expect(chat().companyAnnouncements?.texts[0]?.split('\n').length).toBeGreaterThan(5);
});

it('shows no announcement for an account outside any organization', async () => {
  connection.scenarios.organization('none');
  await open();
  expect(chat().phase).toBe('active');
  expect(chat().companyAnnouncements).toBeNull();
});
