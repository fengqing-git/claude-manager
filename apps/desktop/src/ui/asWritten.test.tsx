import { screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { RequestCard, type RequestItem } from '@/features/claudeChat/PermissionCard';
import { RuleValue } from '@/features/crew/rules/RuleValue';
import { DecidedRow } from '@/features/crew/task/DecidedRow';
import { Well } from '@/noticeWindow/card/Well';
import { renderWithProviders } from '@/test/renderWithProviders';
import css from './AsWritten.module.css?raw';
import { AS_WRITTEN } from './asWritten';

/** Drawn the way its letters are read it would look like `echo ב < א`. */
const COMMAND = 'echo א > ב';

const sources = import.meta.glob<string>(['../features/**/*.tsx', '../noticeWindow/**/*.tsx'], {
  query: '?raw',
  import: 'default',
  eager: true,
});

it('draws every character after the one before it, whatever is around it', () => {
  expect(css).toMatch(/\.asWritten \{\s*direction: ltr;\s*unicode-bidi: isolate-override;\s*\}/);
});

it('is on a command a person decides, and on one that was decided', async () => {
  const request: RequestItem = {
    kind: 'request',
    id: 'r1',
    request: 'permission',
    tool: 'Bash',
    input: { command: COMMAND },
    canRemember: true,
    state: 'pending',
    summary: '',
    suggestions: [],
  };
  const script = { ...request, tool: 'Write', input: { file_path: '/a.sh', content: COMMAND } };
  const decided = { said: 'youApproved', command: COMMAND, holds: null, note: null } as const;
  const card = { tabId: 'tab', position: 1, total: 1, onLink: vi.fn() };
  const drawn = {
    // Its title says the command as well.
    conversation: [<RequestCard key="1" item={request} {...card} />, 2],
    file: [<RequestCard key="5" item={script} {...card} />, 1],
    rule: [<RuleValue key="2" rule={{ kind: 'exact', value: COMMAND }} />, 1],
    notice: [
      <Well
        key="3"
        content={{ text: COMMAND, isCommand: true }}
        isCut={false}
        isRoomy
        onWhole={vi.fn()}
      />,
      1,
    ],
    member: [<DecidedRow key="4" id="u1" decided={decided} />, 1],
  } as const;
  for (const [place, [one, count]] of Object.entries(drawn)) {
    const { user, unmount } = renderWithProviders(one);
    if (place === 'member') {
      await user.click(await screen.findByRole('button', { name: '你核准了這條指令' }));
    }
    const shown = await screen.findAllByText((text) => text.includes(COMMAND));
    expect(shown, place).toHaveLength(count);
    for (const element of shown) {
      expect(element.closest(`.${AS_WRITTEN}`), place).not.toBeNull();
    }
    unmount();
  }
});

it('is wherever a command is drawn with what is hidden in it named', () => {
  const written = Object.entries(sources).filter(([path]) => !path.includes('.test.'));
  const drawing = written.filter(([, source]) => source.includes('<CommandPieces '));
  expect(drawing.length).toBeGreaterThan(8);
  // Once where it comes in, and again where it is put on.
  const without = drawing.filter(([, source]) => source.split('AS_WRITTEN').length < 3);
  expect(without.map(([path]) => path)).toEqual([]);
  // `CommandPieces` alone draws them.
  const apart = written.filter(([, source]) => /\.isHidden \?/.test(source));
  expect(apart.map(([path]) => path)).toEqual([]);
});
