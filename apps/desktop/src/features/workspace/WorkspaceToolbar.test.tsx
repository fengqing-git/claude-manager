import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { setUiPreferences } from '@/app/uiPreferences';
import { unplugged } from '@/features/accounts/disk/missingDiskTestKit';
import { resetStartChoice } from '@/features/accounts/startChoice/startChoiceTestKit';
import { useAccountActions } from '@/features/accounts/useAccountActions';
import {
  BAD_LINK,
  EDIT_PROXY,
  NOT_READ,
  notStored,
  REFUSED,
  toWhatIsMissing,
  UNREACHABLE,
} from '@/features/errors/proxyFixTestKit';
import { useInstanceById } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError, InstanceView } from '@/ipc/types';
import { codexAlone, codexBeside, ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useOpenTab } from './useOpenTab';
import { WorkspaceToolbar } from './WorkspaceToolbar';

function Toolbar({ view }: { view: InstanceView }) {
  const actions = useAccountActions(view);
  const tabs = useOpenTab(view);
  return <WorkspaceToolbar view={view} actions={actions} tabs={tabs} />;
}

describe('the workspace header', () => {
  it('leaves out the running state, the session count and the email while it runs as usual', async () => {
    const view = sampleInstance('work');
    expect(view.status.signedInAs).toBe('me@example.com');
    const { unmount } = renderWithProviders(<Toolbar view={view} />);

    expect(await screen.findByRole('toolbar', { name: '效能' })).toBeVisible();
    expect(screen.queryByText('執行中')).toBeNull();
    expect(screen.queryByText(/個工作階段/)).toBeNull();
    expect(document.body.textContent).not.toContain('me@example.com');
    unmount();
  });

  it('does not repeat “not signed in” either', async () => {
    const work = sampleInstance('work');
    const view = { ...work, status: { ...work.status, signedInAs: null } } satisfies InstanceView;
    const { unmount } = renderWithProviders(<Toolbar view={view} />);

    await screen.findByRole('toolbar', { name: '效能' });
    expect(screen.queryByText(/尚未登入/)).toBeNull();
    unmount();
  });

  it('still says what is going on when the account is not running, without meters', async () => {
    const work = sampleInstance('work');
    const view = {
      ...work,
      status: { ...work.status, state: { kind: 'stopped' } },
    } satisfies InstanceView;
    const { unmount } = renderWithProviders(<Toolbar view={view} />);

    expect(await screen.findByText('已停止')).toBeVisible();
    expect(screen.queryByRole('toolbar', { name: '效能' })).toBeNull();
    unmount();
  });

  it('says when the disk is missing, and starts or opens nothing on it', async () => {
    const { user, unmount } = renderWithProviders(<Toolbar view={unplugged()} />);

    expect(await screen.findByText('磁碟未連接')).toBeVisible();
    expect(screen.queryByText('已停止')).toBeNull();
    expect(screen.getByRole('button', { name: '啟動' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: '更多動作' }));
    const items = await screen.findAllByRole('menuitem');
    const off = items.filter((item) => item.getAttribute('aria-disabled') === 'true');
    // Restart, a new conversation and a new terminal; it can still be shared with or deleted.
    expect(off).toHaveLength(3);
    unmount();
  });

  it.each([
    ['its one command', sampleInstance('work'), ['claude1']],
    ['the command of each agent', codexBeside(sampleInstance('work')), ['claude1', 'codex1']],
    ['Codex’s where it is alone', codexAlone(sampleInstance('work')), ['codex1']],
  ])('says %s beside the name', async (_, view, commands) => {
    const { container, unmount } = renderWithProviders(<Toolbar view={view} />);
    await screen.findByRole('button', { name: '更多動作' });
    const titles = container.querySelector('[data-header-titles]');
    const said = [...(titles?.querySelectorAll('span') ?? [])].map((each) => each.textContent);
    expect(said.filter((each) => /^(claude|codex)\d+$/.test(each ?? ''))).toEqual(commands);
    unmount();
  });

  it.each([
    ['its one command', sampleInstance('work'), ['複製指令']],
    [
      'the command of each agent',
      codexBeside(sampleInstance('work')),
      ['複製 claude1', '複製 codex1'],
    ],
    ['Codex’s where it is alone', codexAlone(sampleInstance('work')), ['複製指令']],
  ])('copies %s from its menu', async (_, view, offered) => {
    const { user, unmount } = renderWithProviders(<Toolbar view={view} />);
    await user.click(await screen.findByRole('button', { name: '更多動作' }));
    const items = await screen.findAllByRole('menuitem');
    const copies = items.map((item) => item.textContent).filter((name) => name?.startsWith('複製'));
    expect(copies).toEqual(offered);
    unmount();
  });
});

/** Research as the background service has it. */
function Research() {
  const view = useInstanceById(ids.research);
  return view ? <Toolbar view={view} /> : null;
}

const failed = (view: InstanceView, error: ApiError): InstanceView => ({
  ...view,
  status: { ...view.status, state: { kind: 'failed', error }, lastError: error },
});

const research = sampleInstance('research');
const lacking = failed(research, notStored('Taipei'));

/** A copy of a company seat, which may not start here whatever its proxy has. */
function keptStopped(): InstanceView {
  return { ...lacking, status: { ...lacking.status, copyBlocked: true } };
}

describe('an account that did not start because of its proxy', () => {
  const REASON = '「Taipei」這個代理要重新填一次';

  afterEach(resetStartChoice);

  it('leads from the sentence to what is missing, and starts once that is there', async () => {
    setUiPreferences({ startWith: { [ids.research]: 'terminal' } });
    const { connection, queryClient, user, unmount } = renderWithProviders(<Research />);
    const call = vi.spyOn(connection.client, 'call');
    await screen.findByText('已停止');
    expect(screen.queryByRole('button', { name: EDIT_PROXY })).toBeNull();
    act(() => {
      queryClient.setQueryData<InstanceView[]>(queryKeys.instances, (views) =>
        views?.map((view) =>
          view.instance.id === ids.research ? failed(view, notStored('Taipei')) : view,
        ),
      );
    });
    expect(await screen.findByText(REASON)).toBeVisible();
    const editor = await toWhatIsMissing(user, screen.getByRole('button', { name: EDIT_PROXY }));
    await user.type(editor.getByLabelText('使用者名稱'), 'me');
    await user.type(editor.getByLabelText('密碼'), 'secret');
    await user.click(editor.getByRole('button', { name: '儲存' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await user.click(screen.getByRole('button', { name: '啟動' }));
    expect(call).toHaveBeenCalledWith('instance.start', { instance: ids.research, wait: false });
    expect(await screen.findByText('正在啟動')).toBeVisible();
    expect(screen.queryByRole('button', { name: EDIT_PROXY })).toBeNull();
    unmount();
  });

  it('is the first the keyboard comes to, and says what it is for', async () => {
    const { user, unmount } = renderWithProviders(<Toolbar view={lacking} />);
    const edit = await screen.findByRole('button', { name: EDIT_PROXY });
    await user.tab();
    expect(edit).toHaveFocus();
    expect(edit).toHaveAccessibleDescription(REASON);
    await user.keyboard('{Enter}');
    expect(await screen.findByRole('dialog', { name: '編輯「Taipei」' })).toBeVisible();
    unmount();
  });

  it.each([
    ['refuses the password', REFUSED, '代理伺服器「Taipei」拒絕了使用者名稱或密碼'],
    ['has a link that no longer works', BAD_LINK, '代理伺服器「Taipei」無法使用'],
  ])('leads to a proxy that %s, too', async (_, error, said) => {
    const { user, unmount } = renderWithProviders(<Toolbar view={failed(research, error)} />);
    const edit = await screen.findByRole('button', { name: EDIT_PROXY });
    expect(edit).toHaveAccessibleDescription(said);
    await user.click(edit);
    expect(await screen.findByRole('dialog', { name: '編輯「Taipei」' })).toBeVisible();
    unmount();
  });

  it.each([
    ['one the company manages', failed(sampleInstance('work'), notStored()), '無法啟動'],
    ['one that only could not be read', failed(research, NOT_READ), '無法啟動'],
    ['one that can’t be reached', failed(research, UNREACHABLE), '無法啟動'],
    ['one that was deleted since', failed(research, notStored('Old Taipei')), '無法啟動'],
    ['a missing disk', failed(unplugged(), notStored('Taipei')), '磁碟未連接'],
    ['a copy the company keeps stopped', keptStopped(), '無法啟動'],
  ])('offers nothing of the kind for %s', async (_, view, said) => {
    const { unmount } = renderWithProviders(
      <>
        <Toolbar view={lacking} />
        <Toolbar view={view} />
      </>,
    );
    // Once the one beside it has its button, this one would too.
    expect(await screen.findAllByRole('button', { name: EDIT_PROXY })).toHaveLength(1);
    const header = within(screen.getAllByRole('banner')[1] as HTMLElement);
    expect(header.getByText(said)).toBeVisible();
    expect(header.queryByRole('button', { name: EDIT_PROXY })).toBeNull();
    unmount();
  });
});
