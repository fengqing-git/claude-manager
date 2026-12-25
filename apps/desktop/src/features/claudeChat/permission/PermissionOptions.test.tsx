import { screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AS_WRITTEN } from '@/ui/asWritten';
import { answerWithOption } from '../chatActions';
import type { ChatItem } from '../chatModel';
import { optionDetail, optionLabel, PermissionOptions, RuleNote } from './PermissionOptions';
import type { PermissionOption, PermissionSuggestion } from './suggestions';

vi.mock('../chatActions', () => ({ answerWithOption: vi.fn() }));

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

const t = i18n.getFixedT('zh-TW');
const english = i18n.getFixedT('en');

const rule = (
  destination: PermissionSuggestion['destination'],
  ...rules: { toolName: string; ruleContent?: string }[]
): PermissionSuggestion => ({ type: 'addRules', rules, behavior: 'allow', destination });

function request(suggestions: readonly (PermissionSuggestion | null)[]): RequestItem {
  return {
    kind: 'request',
    id: 'request-7',
    request: 'permission',
    tool: 'Bash',
    input: { command: 'npm test' },
    canRemember: true,
    state: 'pending',
    summary: '',
    suggestions,
  };
}

const option = (over: Partial<PermissionOption>): PermissionOption => ({
  index: 0,
  kind: 'rule',
  scope: 'session',
  subjects: ['Bash(npm test)'],
  file: null,
  ...over,
});

beforeEach(() => vi.mocked(answerWithOption).mockClear());

describe('what an option says', () => {
  it('names the rules as the CLI writes them, and a bare tool as every use of it', () => {
    expect(optionLabel(option({}), t)).toBe('這段對話都允許 Bash(npm test)');
    expect(optionLabel(option({ subjects: ['Read'] }), t)).toBe('這段對話都允許 Read 的所有動作');
    expect(optionLabel(option({ subjects: ['Read'] }), english)).toBe(
      'Allow every use of Read for this conversation',
    );
  });

  it('lists at most three subjects, then an ellipsis', () => {
    const many = option({ subjects: ['Bash(a)', 'Bash(b)', 'Bash(c)', 'Bash(d)'] });
    expect(optionLabel(many, t)).toBe('這段對話都允許 Bash(a)、Bash(b)、Bash(c)…');
    expect(optionLabel(many, english)).toBe(
      'Allow Bash(a), Bash(b), Bash(c)… for this conversation',
    );
  });

  it('says where each scope keeps it', () => {
    const local = option({ scope: 'local', file: '.claude/settings.local.json' });
    expect(optionLabel(local, t)).toBe('這個專案都允許 Bash(npm test)（只有這個帳號）');
    expect(optionDetail(local, t)).toBe('會寫入 .claude/settings.local.json');
    expect(optionLabel(option({ scope: 'project', file: '.claude/settings.json' }), t)).toMatch(
      /和其他人共用/,
    );
    expect(optionLabel(option({ scope: 'user', file: '~/.claude/settings.json' }), t)).toBe(
      '所有專案都允許 Bash(npm test)',
    );
    expect(optionDetail(option({}), t)).toBe('只在這段對話有效');
  });

  it('names a mode by the menu’s name for it, and a folder by its path', () => {
    expect(optionLabel(option({ kind: 'mode', subjects: ['acceptEdits'] }), t)).toBe(
      '允許，並切換到「自動接受編輯」',
    );
    expect(
      optionLabel(option({ kind: 'directory', scope: 'local', subjects: ['/home/u/lib'] }), t),
    ).toBe('允許，並讓 Claude 存取 /home/u/lib');
  });
});

describe('the options on a card', () => {
  it('are one button when the CLI offers one, and answer with its index', async () => {
    // The first entry failed the checks: the option keeps the index the CLI gave it.
    const { user } = renderWithProviders(
      <PermissionOptions
        tabId="tab"
        item={request([null, rule('localSettings', { toolName: 'Bash', ruleContent: 'npm test' })])}
      />,
    );
    const button = await screen.findByRole('button', {
      name: '這個專案都允許 Bash(npm test)（只有這個帳號）',
    });
    await user.click(button);
    expect(answerWithOption).toHaveBeenCalledExactlyOnceWith(
      'tab',
      'request-7',
      expect.objectContaining({ index: 1, scope: 'local', file: '.claude/settings.local.json' }),
      '這個專案都允許 Bash(npm test)（只有這個帳號）',
    );
  });

  it('are a menu when there are several, each with its detail line', async () => {
    const { user } = renderWithProviders(
      <PermissionOptions
        tabId="tab"
        item={request([
          rule('session', { toolName: 'Bash', ruleContent: 'npm test' }),
          { type: 'setMode', mode: 'acceptEdits', destination: 'session' },
          rule('userSettings', { toolName: 'Bash' }),
        ])}
      />,
    );
    await user.click(await screen.findByRole('button', { name: '之後都允許' }));
    const menu = await screen.findByRole('menu', { name: '之後都允許' });
    const items = within(menu).getAllByRole('menuitem');
    expect(items.map((item) => item.textContent)).toEqual([
      '這段對話都允許 Bash(npm test)只在這段對話有效',
      '允許，並切換到「自動接受編輯」只在這段對話有效',
      '所有專案都允許 Bash 的所有動作會寫入 ~/.claude/settings.json',
    ]);
    await user.click(items[1] as HTMLElement);
    expect(answerWithOption).toHaveBeenCalledWith(
      'tab',
      'request-7',
      expect.objectContaining({ index: 1, kind: 'mode' }),
      '允許，並切換到「自動接受編輯」',
    );
  });

  it('leave out every shape whose effect cannot be said exactly', async () => {
    const { container } = renderWithProviders(
      <PermissionOptions
        tabId="tab"
        item={request([
          {
            type: 'replaceRules',
            rules: [{ toolName: 'Bash' }],
            behavior: 'allow',
            destination: 'session',
          },
          {
            type: 'removeRules',
            rules: [{ toolName: 'Bash' }],
            behavior: 'allow',
            destination: 'session',
          },
          {
            type: 'addRules',
            rules: [{ toolName: 'Bash' }],
            behavior: 'deny',
            destination: 'session',
          },
          {
            type: 'addRules',
            rules: [{ toolName: 'Bash' }],
            behavior: 'ask',
            destination: 'session',
          },
          {
            type: 'addRules',
            rules: [{ toolName: 'Bash' }],
            behavior: 'allow',
            destination: 'cliArg',
          },
          { type: 'setMode', mode: 'bypassPermissions', destination: 'session' },
          { type: 'setMode', mode: 'dontAsk', destination: 'session' },
          { type: 'removeDirectories', directories: ['/tmp'], destination: 'session' },
        ])}
      />,
    );
    // Rendered inside the providers' frame: nothing of its own is drawn.
    expect(container.querySelector('button')).toBeNull();
  });
});

describe('a rule on a card', () => {
  /** Drawn the way its letters are read it would look like `echo ב < א`. */
  const TURNED = 'echo א > ב';
  const turned = rule('session', { toolName: 'Bash', ruleContent: TURNED });

  /** Everything that says `words`, each drawn as it is written. */
  async function written(words: string, count: number) {
    const drawn = await screen.findAllByText((text) => text.includes(words));
    expect(drawn).toHaveLength(count);
    for (const element of drawn) expect(element.closest(`.${AS_WRITTEN}`)).not.toBeNull();
  }

  it('is drawn character by character: on its button, in the tip over it and in the menu', async () => {
    const { user, unmount } = renderWithProviders(
      <PermissionOptions tabId="tab" item={request([turned])} />,
    );
    await user.pointer({ target: document.body });
    await user.hover(await screen.findByRole('button', { name: `這段對話都允許 Bash(${TURNED})` }));
    await screen.findByRole('tooltip');
    await written(TURNED, 2);
    unmount();

    const everywhere = rule('userSettings', { toolName: 'Bash', ruleContent: TURNED });
    const several = renderWithProviders(
      <PermissionOptions tabId="tab" item={request([turned, everywhere])} />,
    );
    await several.user.click(await screen.findByRole('button', { name: '之後都允許' }));
    await screen.findByRole('menu');
    await written(TURNED, 2);
  });

  it('is so in the sentence over the button too', async () => {
    const words = [
      { code: 'codex_card_rule_prefix', params: { command: TURNED }, text: '…', place: 'said' },
    ] as const;
    renderWithProviders(<RuleNote tabId="tab" item={{ ...request([]), words }} />);
    await written(TURNED, 1);
  });

  it('names what a reader would not see in it, and is answered as it is', async () => {
    const hidden = rule('session', { toolName: 'Bash', ruleContent: 'npm\u3164test' });
    const { user } = renderWithProviders(
      <PermissionOptions tabId="tab" item={request([hidden])} />,
    );
    await user.click(
      await screen.findByRole('button', { name: '這段對話都允許 Bash(npm⟨U+3164⟩test)' }),
    );
    expect(answerWithOption).toHaveBeenCalledExactlyOnceWith(
      'tab',
      'request-7',
      expect.objectContaining({ subjects: ['Bash(npm\u3164test)'] }),
      '這段對話都允許 Bash(npm\u3164test)',
    );
  });
});
