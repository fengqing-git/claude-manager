// The sign-in files the login run reads and writes, and what its test runs print.
import { BOLD, CYAN, DIM, GRAY, GREEN, RED, RESET, YELLOW } from '../scripts/ansi';

export const VALIDATE = `const EMAIL = /^[^\\s@]+@[^\\s@]+\\.[^\\s@]+$/;

export function validateEmail(value: string): boolean {
  return EMAIL.test(value.trim());
}`;

export const VALIDATE_NEXT = `export const MIN_PASSWORD_LENGTH = 8;

export interface LoginErrors {
  email?: 'required' | 'invalid';
  password?: 'required' | 'tooShort';
}

export function validateEmail(value: string): boolean {
  return EMAIL.test(value.trim());
}

export function validateLogin(email: string, password: string): LoginErrors {
  const errors: LoginErrors = {};
  if (email.trim() === '') errors.email = 'required';
  else if (!validateEmail(email)) errors.email = 'invalid';
  if (password === '') errors.password = 'required';
  else if (password.length < MIN_PASSWORD_LENGTH) errors.password = 'tooShort';
  return errors;
}`;

export const FORM = `import { useState } from 'react';
import { signIn } from '../api/auth';
import { validateEmail } from './validate';
import styles from './LoginForm.module.css';

export function LoginForm({ onSignedIn }: { onSignedIn: () => void }) {
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [isBusy, setIsBusy] = useState(false);

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!validateEmail(email)) {
      alert('Email is not valid');
      return;
    }
    setIsBusy(true);
    try {
      await signIn(email, password);
      onSignedIn();
    } finally {
      setIsBusy(false);
    }
  };

  return (
    <form className={styles.form} onSubmit={submit}>
      <label>
        Email
        <input type="email" value={email} onChange={(e) => setEmail(e.target.value)} />
      </label>
      <label>
        Password
        <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} />
      </label>
      <button type="submit" disabled={isBusy}>Sign in</button>
    </form>
  );
}`;

export const FORM_TEST = `import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { LoginForm } from './LoginForm';

async function submit(email: string, password: string) {
  const user = userEvent.setup();
  render(<LoginForm onSignedIn={vi.fn()} />);
  if (email) await user.type(screen.getByLabelText('Email'), email);
  if (password) await user.type(screen.getByLabelText('Password'), password);
  await user.click(screen.getByRole('button', { name: 'Sign in' }));
}

describe('LoginForm', () => {
  it('shows a field error for a malformed email', async () => {
    await submit('zoe@', 'long enough');
    expect(screen.getByText('Email 格式不正確')).toBeVisible();
  });

  it('shows a field error for a short password', async () => {
    await submit('zoe@example.com', 'short');
    expect(screen.getByText('密碼至少要 8 個字元')).toBeVisible();
  });

  it('asks for both fields when they are empty', async () => {
    await submit('', '');
    expect(screen.getByText('請輸入 Email')).toBeVisible();
    expect(screen.getByText('請輸入密碼')).toBeVisible();
  });

  it('never opens an alert', async () => {
    const alert = vi.spyOn(window, 'alert');
    await submit('nope', '');
    expect(alert).not.toHaveBeenCalled();
  });
});`;

/** `vitest run src/login` in color: one test red, or all of them green. */
export function vitest(worktree: string, isGreen: boolean): string {
  const head = `${BOLD}${CYAN} RUN ${RESET} ${CYAN}v3.2.4 ${RESET}${GRAY}${worktree}${RESET}\n`;
  const pass = (name: string, ms: number) => `   ${GREEN}✓${RESET} ${name}${GRAY} ${ms}ms${RESET}`;
  const formLine = isGreen
    ? ` ${GREEN}✓${RESET} src/login/LoginForm.test.tsx ${DIM}(4 tests)${RESET}${YELLOW} 388ms${RESET}`
    : ` ${RED}❯${RESET} src/login/LoginForm.test.tsx ${DIM}(4 tests | ${RESET}${RED}1 failed${RESET}${DIM})${RESET}${YELLOW} 402ms${RESET}`;
  const lines = [
    head,
    ` ${GREEN}✓${RESET} src/login/validate.test.ts ${DIM}(6 tests)${RESET}${GREEN} 4ms${RESET}`,
    formLine,
    pass('shows a field error for a malformed email', 141),
    isGreen
      ? pass('shows a field error for a short password', 97)
      : `   ${RED}× shows a field error for a short password${RESET}${GRAY} 1012ms${RESET}`,
    pass('asks for both fields when they are empty', 88),
    pass('never opens an alert', 62),
    '',
  ];
  if (!isGreen) {
    lines.push(
      `${RED}⎯⎯⎯⎯⎯⎯⎯ Failed Tests 1 ⎯⎯⎯⎯⎯⎯⎯${RESET}`,
      '',
      `${BOLD}${RED} FAIL ${RESET} src/login/LoginForm.test.tsx > LoginForm > shows a field error for a short password`,
      `${RED}${BOLD}TestingLibraryElementError${RESET}${RED}: Unable to find an element with the text: 密碼至少要 8 個字元${RESET}`,
      '',
      `${GRAY} ❯ src/login/LoginForm.test.tsx:23:19${RESET}`,
      `     21|   it('shows a field error for a short password', async () => {`,
      `     22|     await submit('zoe@example.com', 'short');`,
      `     23|     expect(screen.getByText('密碼至少要 8 個字元')).toBeVisible();`,
      `       |                   ${RED}^${RESET}`,
      '',
    );
  }
  lines.push(
    isGreen
      ? `${DIM} Test Files ${RESET} ${BOLD}${GREEN}2 passed${RESET}${GRAY} (2)${RESET}`
      : `${DIM} Test Files ${RESET} ${BOLD}${RED}1 failed${RESET}${DIM} | ${RESET}${BOLD}${GREEN}1 passed${RESET}${GRAY} (2)${RESET}`,
    isGreen
      ? `${DIM}      Tests ${RESET} ${BOLD}${GREEN}10 passed${RESET}${GRAY} (10)${RESET}`
      : `${DIM}      Tests ${RESET} ${BOLD}${RED}1 failed${RESET}${DIM} | ${RESET}${BOLD}${GREEN}9 passed${RESET}${GRAY} (10)${RESET}`,
    `${DIM}   Duration ${RESET} ${isGreen ? '1.41' : '1.62'}s`,
  );
  return lines.join('\n');
}
