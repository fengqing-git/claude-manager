// What the tests of the places that offer to enter an account's proxy again have in common.
import { screen, waitFor, within } from '@testing-library/react';
import type { UserEvent } from '@testing-library/user-event';
import { expect } from 'vitest';
import { apiError } from '@/ipc/errors';
import type { ApiError } from '@/ipc/types';

export const EDIT_PROXY = '編輯代理伺服器';

/** Nothing is stored on this computer for `proxy`; one the company manages is not named. */
export function notStored(proxy?: string): ApiError {
  return apiError('keychain_failed', 'nothing is stored for the proxy', {
    reason: 'not_stored',
    ...(proxy ? { proxy } : {}),
  });
}

/** It could not be read just now: it is there, and trying again helps. */
export const NOT_READ = apiError('keychain_failed', 'the keychain does not answer', {
  proxy: 'Taipei',
});

/** It answers, and refuses who asks. */
export const REFUSED = apiError('proxy_auth_failed', 'the proxy refused the password', {
  proxy: 'Taipei',
});

/** What is stored for it can no longer be used. */
export const BAD_LINK = apiError('proxy_link_invalid', 'the front node is missing', {
  proxy: 'Taipei',
  reason: 'front_unclear',
});

/** It does not answer now and may come back by itself, though an ErrorNotice has the button. */
export const UNREACHABLE = apiError('proxy_exit_unreachable', 'no answer behind the front node', {
  proxy: 'Taipei',
});

/** Presses `button`, which opens the proxy Taipei at what has to be entered again. */
export async function toWhatIsMissing(user: UserEvent, button: HTMLElement) {
  await user.click(button);
  const editor = within(await screen.findByRole('dialog', { name: '編輯「Taipei」' }));
  await waitFor(() => expect(editor.getByLabelText('使用者名稱')).toHaveFocus());
  return editor;
}
