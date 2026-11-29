import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { groupRows, TranscriptFrame } from '../ChatTranscript';
import type { ChatItem } from '../chatModel';
import { WorktreeRow, type WorktreeRowItem } from './WorktreeRow';

const item = (change: Partial<WorktreeRowItem> = {}): WorktreeRowItem => ({
  change: 'created',
  name: 'fix-login',
  branch: 'worktree-fix-login',
  base: 'fresh',
  defaultBranch: 'main',
  ...change,
});

async function row(shown: WorktreeRowItem, language?: 'en') {
  renderWithProviders(
    <div role="log">
      <WorktreeRow item={shown} />
    </div>,
    { language },
  );
  return screen.findByRole('log');
}

describe('a worktree made for the conversation', () => {
  it('says its name, its branch and the default branch it started from', async () => {
    expect((await row(item())).textContent).toBe(
      '已建立 worktree fix-login · 分支 worktree-fix-login · 從 main',
    );
  });

  it('says so in English too', async () => {
    expect((await row(item(), 'en')).textContent).toBe(
      'Created the worktree fix-login · branch worktree-fix-login · from main',
    );
  });

  it('names no branch it started from when the default one is not known', async () => {
    expect((await row(item({ defaultBranch: null }))).textContent).toBe(
      '已建立 worktree fix-login · 分支 worktree-fix-login · 從預設起點',
    );
  });

  it('names the default start in English too', async () => {
    expect((await row(item({ defaultBranch: null }), 'en')).textContent).toBe(
      'Created the worktree fix-login · branch worktree-fix-login · from the default start',
    );
  });

  it('says when it started from the branch the folder was on', async () => {
    expect((await row(item({ base: 'head' }))).textContent).toBe(
      '已建立 worktree fix-login · 分支 worktree-fix-login · 從目前的分支',
    );
  });

  it('leaves out a branch it does not have, and a start nobody told', async () => {
    expect((await row(item({ branch: null, base: null }))).textContent).toBe(
      '已建立 worktree fix-login',
    );
  });
});

describe('a worktree that was already there', () => {
  it('is opened, and started from nowhere new', async () => {
    expect((await row(item({ change: 'opened' }))).textContent).toBe(
      '已開啟 worktree fix-login · 分支 worktree-fix-login',
    );
  });
});

describe('Claude going into a worktree and coming back', () => {
  it('names the worktree and its branch on the way in', async () => {
    expect((await row(item({ change: 'entered', base: null }))).textContent).toBe(
      '進入 worktree fix-login · 分支 worktree-fix-login',
    );
  });

  it('still says so when nobody said which worktree it was', async () => {
    expect(
      (await row(item({ change: 'entered', name: '', branch: null, base: null }))).textContent,
    ).toBe('進入 worktree');
  });

  it('names only the worktree on the way out', async () => {
    expect((await row(item({ change: 'left', base: null }))).textContent).toBe(
      '離開 worktree fix-login',
    );
  });

  it('says it left when the worktree has no name', async () => {
    expect(
      (await row(item({ change: 'left', name: '', branch: null, base: null }))).textContent,
    ).toBe('離開 worktree');
  });
});

describe('the row in the conversation', () => {
  it('sets the names apart from the words around them', async () => {
    const log = await row(item());
    const names = [...log.querySelectorAll('.name')].map((name) => name.textContent);
    expect(names).toEqual(['fix-login', 'worktree-fix-login', 'main']);
  });

  it('breaks between its parts, not inside them', async () => {
    const log = await row(item());
    const parts = [...log.querySelectorAll('.part')].map((part) => part.textContent);
    expect(parts).toEqual([
      '已建立 worktree fix-login · ',
      '分支 worktree-fix-login · ',
      '從 main',
    ]);
  });

  it('stands among the other rows of a running conversation', async () => {
    const items: ChatItem[] = [
      { kind: 'worktree', id: 'worktree-start', ...item() },
      { kind: 'user', id: 'u1', text: '修正登入逾時', images: [] },
      { kind: 'assistant', id: 'a1', text: '我先看 session 的設定。' },
      { kind: 'worktree', id: 't9', ...item({ change: 'left', base: null }) },
    ];
    renderWithProviders(
      <TranscriptFrame
        tabId="tab"
        rows={groupRows(items)}
        isRunning={false}
        isLive
        onShowTerminal={() => {}}
      />,
    );
    const log = await screen.findByRole('log');
    const rows = [...log.querySelectorAll('.row')].map((element) => element.textContent);
    expect(rows).toEqual([
      '已建立 worktree fix-login · 分支 worktree-fix-login · 從 main',
      '離開 worktree fix-login',
    ]);
    // The first one came before anything was asked: there is no reply under it to act on.
    const first = log.querySelector('.row');
    expect(first?.compareDocumentPosition(within(log).getByText('修正登入逾時'))).toBe(
      Node.DOCUMENT_POSITION_FOLLOWING,
    );
  });
});
