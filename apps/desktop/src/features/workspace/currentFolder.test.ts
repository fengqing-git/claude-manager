import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { FolderView } from '@/ipc/types';
import { ids, sampleSnapshot } from '@/test/fixtures';
import { currentFolderOf, type FolderNotes, type NotedFolder, notesAfter } from './currentFolder';

const APP = '/Users/me/Developer/app';
const WEBSITE = '/Users/me/Developer/website';
const HOME = '/Users/me/Claude Manager/Work';

function folders(change: Partial<FolderView> = {}): FolderView[] {
  const shared = sampleSnapshot().folders;
  const app = shared.find((folder) => folder.path === APP);
  if (!app) throw new Error('no sample folder');
  return [
    { ...app, instances: [ids.work], ...change },
    { ...app, path: HOME, instances: [ids.work], workspaceOf: ids.work },
  ];
}

/** Chosen in the list. */
const chosen = (path: string): NotedFolder => ({ path, isChosen: true });
/** Where the tab on screen runs. */
const tabIn = (path: string): NotedFolder => ({ path, isChosen: false });

const inProject = (path: string) => ({ kind: 'project', path });
const onThisComputer = { kind: 'thisComputer' };

describe('the current folder', () => {
  it('is the folder noted, or one inside a shared folder, while it is there', () => {
    expect(currentFolderOf(chosen(APP), folders(), ids.work)).toEqual(inProject(APP));
    const web = `${APP}/packages/web`;
    expect(currentFolderOf(tabIn(web), folders(), ids.work)).toEqual(inProject(web));
  });

  it('is none before anything was chosen or opened, and until the folders are known', () => {
    expect(currentFolderOf(undefined, folders(), ids.work)).toEqual({ kind: 'none' });
    expect(currentFolderOf(chosen(APP), undefined, ids.work)).toEqual({ kind: 'none' });
  });

  it('gives way to this computer once the account can no longer open it', () => {
    const theirs = folders({ instances: [ids.personal] });
    expect(currentFolderOf(chosen(APP), theirs, ids.work)).toEqual(onThisComputer);
    expect(currentFolderOf(chosen(APP), [], ids.work)).toEqual(onThisComputer);
    const replaced = folders({ state: 'changed' });
    expect(currentFolderOf(chosen(APP), replaced, ids.work)).toEqual(onThisComputer);
    // Only in the account's Linux: no tab can open there.
    const scratch = chosen('/home/claude/scratch');
    expect(currentFolderOf(scratch, folders(), ids.work)).toEqual(onThisComputer);
  });

  it('stays while the folder can’t be found or read: what opens there says why', () => {
    for (const state of ['missing', 'inaccessible'] as const) {
      expect(currentFolderOf(chosen(APP), folders({ state }), ids.work)).toEqual(inProject(APP));
      const worktree = tabIn(`${APP}/.claude/worktrees/fix-login`);
      expect(currentFolderOf(worktree, folders({ state }), ids.work)).toEqual(inProject(APP));
    }
  });

  it('is this computer in the account’s own folder, also when it lies in a shared one', () => {
    for (const shared of [folders(), folders({ path: '/Users/me' })]) {
      expect(currentFolderOf(tabIn(HOME), shared, ids.work)).toEqual(onThisComputer);
      expect(currentFolderOf(chosen(`${HOME}/`), shared, ids.work)).toEqual(onThisComputer);
    }
  });

  it('is a folder made inside this computer’s own, like any other project', () => {
    const inside = `${HOME}/my-app`;
    expect(currentFolderOf(chosen(inside), folders(), ids.work)).toEqual(inProject(inside));
    expect(currentFolderOf(tabIn(inside), folders(), ids.work)).toEqual(inProject(inside));
  });

  it('compares Windows folders however they are spelled', () => {
    const shared = folders({ path: '\\\\?\\C:\\Dev\\App' });
    const app = 'c:\\dev\\app';
    expect(currentFolderOf(chosen(app), shared, ids.work)).toEqual(inProject(app));
  });
});

describe('the current folder of a tab in a worktree', () => {
  const ofTab = (cwd: string, shared: FolderView[] = folders()) =>
    currentFolderOf(tabIn(cwd), shared, ids.work);

  it('is its repository, so nothing opens where another conversation works', () => {
    expect(ofTab(`${APP}/.claude/worktrees/fix-login`)).toEqual(inProject(APP));
    expect(ofTab(`${APP}/.claude/worktrees/fix-login/src`)).toEqual(inProject(APP));
    const web = `${APP}/packages/web`;
    expect(ofTab(`${web}/.claude/worktrees/fix-login`)).toEqual(inProject(web));
    // The outermost one, as in the list.
    expect(ofTab(`${APP}/.claude/worktrees/a/.claude/worktrees/b`)).toEqual(inProject(APP));
  });

  it('is its repository on Windows too, with either separator', () => {
    const shared = folders({ path: 'C:\\Dev\\App' });
    for (const rest of ['\\.claude\\worktrees\\fix\\src', '/.claude/worktrees/fix']) {
      expect(ofTab(`C:\\Dev\\App${rest}`, shared)).toEqual(inProject('C:\\Dev\\App'));
    }
    const drive = folders({ path: 'D:\\' });
    expect(ofTab('D:\\.claude\\worktrees\\fix', drive)).toEqual(inProject('D:\\'));
  });

  it('is the folder itself when that is no worktree, or its repository is not shared', () => {
    for (const cwd of [`${APP}/.claude/worktrees`, `${APP}/.claude/worktreesx/a`]) {
      expect(ofTab(cwd)).toEqual(inProject(cwd));
    }
    const alone = '/Users/me/other/.claude/worktrees/x/app';
    const shared = folders({ path: alone });
    expect(ofTab(alone, shared)).toEqual(inProject(alone));
    expect(ofTab(`${alone}/.claude/worktrees/fix`, shared)).toEqual(inProject(alone));
  });

  it('is the worktree once its own folder is chosen in the list', () => {
    const worktree = `${APP}/.claude/worktrees/fix-login`;
    expect(currentFolderOf(chosen(worktree), folders(), ids.work)).toEqual(inProject(worktree));
  });
});

describe('what is noted as tabs come and go', () => {
  let notes: FolderNotes;
  let stop: () => void;
  const store = () => useTerminalStore.getState();

  beforeEach(() => {
    notes = { noted: {}, opened: {} };
    stop = useTerminalStore.subscribe((state, previous) => {
      notes = notesAfter(notes, state, previous);
    });
  });

  afterEach(() => {
    stop();
    store().closeAll();
    useTerminalStore.setState({ recentFolders: [] });
  });

  it('follows the tab on screen, for each account by itself', () => {
    const first = store().openTab(1, 'claude', APP);
    store().openTab(1, 'shell', WEBSITE);
    store().openTab(2, 'claude', HOME);
    expect(notes.noted).toEqual({ 1: tabIn(WEBSITE), 2: tabIn(HOME) });
    store().activateTab(1, first);
    expect(notes.noted).toEqual({ 1: tabIn(APP), 2: tabIn(HOME) });
  });

  it('leaves a folder chosen later alone until another tab comes on screen', () => {
    const app = store().openTab(1, 'claude', APP);
    const website = store().openTab(1, 'claude', WEBSITE);
    notes = { ...notes, noted: { 1: chosen(HOME) } };
    store().updateTab(website, { phase: 'ready' });
    store().closeTab(app);
    expect(notes.noted).toEqual({ 1: chosen(HOME) });
    store().openTab(1, 'claude', APP);
    expect(notes.noted).toEqual({ 1: tabIn(APP) });
  });

  it('is not moved by a sub-session that starts out of sight', () => {
    const parent = store().openTab(1, 'claude', APP);
    store().openTab(1, 'claude', WEBSITE, { parent, isBackground: true });
    expect(notes.noted).toEqual({ 1: tabIn(APP) });
    expect(notes.opened).toEqual({ 1: parent });
  });

  it('stays in the folder once the last tab there is closed, and forgets it with the window', () => {
    store().closeTab(store().openTab(1, 'claude', APP));
    expect(notes).toEqual({ noted: { 1: tabIn(APP) }, opened: {} });
    store().closeAll();
    expect(notes).toEqual({ noted: {}, opened: {} });
  });

  it('is the folder of the tab put back on screen after a relaunch, which is not a new one', () => {
    const id = store().openTab(1, 'claude', APP);
    const tab: TerminalTab = {
      ...(store().tabs[id] as TerminalTab),
      held: { kind: 'attaching' },
    };
    store().closeAll();
    store().restoreTabs(1, [tab], { active: tab.id, collapsed: [] });
    expect(notes).toEqual({ noted: { 1: tabIn(APP) }, opened: {} });
  });

  it('tells a tab that just opened from one brought back on screen', () => {
    const first = store().openTab(1, 'claude', APP);
    const second = store().openTab(1, 'claude', APP);
    expect(notes.opened).toEqual({ 1: second });
    store().activateTab(1, first);
    expect(notes.opened).toEqual({});
  });
});
