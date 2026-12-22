import { render, screen } from '@testing-library/react';
import { I18nextProvider } from 'react-i18next';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { words } from '../words/words';
import { Well, type WellProps } from './Well';

/** How high the text is laid out, which jsdom can't know. */
let height = 0;

beforeEach(() => {
  void words.changeLanguage('zh-TW');
  vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockImplementation(() => height);
});
afterEach(() => {
  height = 0;
});

function show(props: Partial<WellProps> & { text?: string } = {}) {
  const { text = 'cargo test', ...rest } = props;
  const onWhole = vi.fn();
  const view = render(
    <I18nextProvider i18n={words}>
      <Well content={{ text, isCommand: true }} isCut={false} isRoomy onWhole={onWhole} {...rest} />
    </I18nextProvider>,
  );
  return { ...view, isWhole: () => onWhole.mock.lastCall?.[0] };
}

const lines = (count: number) => count * 18 + 18;

describe('what a decision is about', () => {
  it('is in sight as a whole, for ten full lines and more', () => {
    height = lines(14);
    const { isWhole } = show();
    expect(isWhole()).toBe(true);
    expect(screen.queryByText(/還有/)).toBeNull();
  });

  it('says how many lines are missing', () => {
    height = lines(24);
    const { isWhole } = show();
    expect(isWhole()).toBe(false);
    expect(screen.getByText('還有 19 行')).toBeInTheDocument();
  });

  it('takes less room where no yes is given anyway', () => {
    height = lines(14);
    const { isWhole } = show({ isRoomy: false });
    expect(isWhole()).toBe(false);
    expect(screen.getByText('還有 9 行')).toBeInTheDocument();
  });

  it('is never whole when the daemon sent only the start of it', () => {
    height = lines(2);
    const { isWhole } = show({ isCut: true });
    expect(isWhole()).toBe(false);
    expect(screen.getByText('後面還有，這裡放不下')).toBeInTheDocument();
  });

  it('shows its characters as they are, and those that hide by name', () => {
    const { container } = show({ text: '<b>rm</b>  -rf a\u200bb\n\ttrue' });
    const text = container.querySelector('pre');
    expect(text?.textContent).toContain('<b>rm</b>  -rf a');
    expect(text?.textContent).toContain('\n\ttrue');
    expect(text?.textContent).not.toContain('\u200b');
    expect(text?.querySelector('b')).toBeNull();
    expect(text?.querySelectorAll('span')).toHaveLength(1);
  });
});
