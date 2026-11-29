// The calls of the scripted turn that shows one of each kind of tool, with what each gave back.
import {
  bashDetail,
  fetchDetail,
  hunk,
  imageDetail,
  patchDetail,
  SMALL_PNG,
  SMALL_PNG_BYTES,
  sourcesDetail,
} from './toolDetails';

export interface ShowcaseCall {
  /** Unique within the turn. */
  key: string;
  tool: string;
  input: Record<string, unknown>;
  isError: boolean;
  text: string;
  detail?: Record<string, unknown>;
}

const ESC = '\x1b';
const sgr = (codes: string) => `${ESC}[${codes}m`;
const RESET = sgr('0');

/** A test run in colour: bold, dim, italic, underline, plain and bright colours. */
const TEST_RUN = [
  `${sgr('1;32')}   Compiling${RESET} auth v0.3.1 (/home/claude/app)`,
  `${sgr('1;32')}    Finished${RESET} ${sgr('2')}\`test\` profile [unoptimized + debuginfo] in 4.21s${sgr('22')}`,
  `${sgr('1;32')}     Running${RESET} unittests src/lib.rs`,
  '',
  'running 8 tests',
  `test token::refreshes_before_expiry ... ${sgr('32')}ok${RESET}`,
  `test token::refreshes_after_expiry ... ${sgr('32')}ok${RESET}`,
  `test token::keeps_a_fresh_token ... ${sgr('32')}ok${RESET}`,
  `test session::restores_after_restart ... ${sgr('32')}ok${RESET}`,
  `test session::times_out ... ${sgr('33')}ignored${RESET}`,
  `test client::retries_three_times ... ${sgr('32')}ok${RESET}`,
  `test client::gives_up_after_limit ... ${sgr('32')}ok${RESET}`,
  `test client::backs_off ... ${sgr('92')}ok${RESET} ${sgr('2')}(slow: 1.2s)${RESET}`,
  '',
  `test result: ${sgr('1;32')}ok${RESET}. 7 passed; 0 failed; ${sgr('33')}1 ignored${RESET}; finished in 1.42s`,
  // An erase-line sequence and a hyperlink: only colour and style survive in the view.
  `${ESC}[2K${sgr('3')}note:${sgr('23')} docs at ${ESC}]8;;https://doc.rust-lang.org/cargo${ESC}\\${sgr('4')}doc.rust-lang.org/cargo${sgr('24')}${ESC}]8;;${ESC}\\`,
  `${sgr('91')}warning${RESET}: 1 test ignored ${sgr('94')}(run with --ignored)${RESET}`,
].join('\n');

/** What a person reads of the run once its escape sequences are gone. */
// biome-ignore lint/suspicious/noControlCharactersInRegex: escape sequences are what it removes
const plain = (text: string) => text.replace(/\x1b\][^\x1b]*\x1b\\|\x1b\[[0-9;]*[A-Za-z]/g, '');

const AUTH_HUNK_ONE = [
  " /// Loads the session's token and refreshes it with the server.",
  ' pub async fn refresh_session(store: &Store, client: &Client) -> Result<Token> {',
  '     let token = store.load()?;',
  '-    if token.is_expired() {',
  '-        return Err(AuthError::Expired);',
  '-    }',
  '+    if token.expires_within(REFRESH_MARGIN) {',
  '+        let fresh = refresh(client, &token).await?;',
  '+        store.save(fresh.clone())?;',
  '+        return Ok(fresh);',
  '+    }',
  '-    tracing::debug!("refreshing");',
  '+    tracing::debug!(expires_at = token.expires_at, "refreshing");',
  '     let response = client',
  '         .post(TOKEN_URL)',
  '+        .timeout(REQUEST_TIMEOUT)',
  '         .form(&token.refresh_form())',
  '         .send()',
  '-        .await?;',
  '+        .await?',
  '+        .error_for_status()?;',
  '-    let body: TokenBody = response.json().await?;',
  '-    store.save(body.into())',
  '+    let body: TokenBody = response',
  '+        .json()',
  '+        .await',
  '+        .map_err(AuthError::Malformed)?;',
  '+    store.save(body.into())?;',
  '+    Ok(store.load()?)',
  ' }',
];

const AUTH_HUNK_TWO = [
  ' /// Refreshes the token a background client holds.',
  ' pub async fn refresh_client(store: &Store, client: &Client) -> Result<Token> {',
  '     let token = store.load()?;',
  '-    if token.is_expired() {',
  '-        return Err(AuthError::Expired);',
  '-    }',
  '+    if token.expires_within(REFRESH_MARGIN) {',
  '+        let fresh = refresh(client, &token).await?;',
  '+        store.save(fresh.clone())?;',
  '+        return Ok(fresh);',
  '+    }',
  '     let response = client',
  '         .post(TOKEN_URL)',
  '-        .header("x-client", "background")',
  '+        .header("x-client", CLIENT_NAME)',
  '+        .timeout(REQUEST_TIMEOUT)',
  '         .form(&token.refresh_form())',
  '         .send()',
  '-        .await?;',
  '+        .await?',
  '+        .error_for_status()?;',
  '-    let body: TokenBody = response.json().await?;',
  '-    store.save(body.into())',
  '+    let body: TokenBody = response',
  '+        .json()',
  '+        .await',
  '+        .map_err(AuthError::Malformed)?;',
  '+    store.save(body.into())?;',
  '+    Ok(store.load()?)',
  ' }',
];

const NEW_TEST = [
  'use auth::{refresh, Token};',
  '',
  '#[tokio::test]',
  'async fn refreshes_a_minute_before_expiry() {',
  '    let token = Token::expiring_in(59);',
  '    assert!(refresh(&client(), &token).await.is_ok());',
  '}',
  '',
  '#[tokio::test]',
  'async fn keeps_a_token_with_time_left() {',
  '    let token = Token::expiring_in(3600);',
  '    assert_eq!(refresh(&client(), &token).await.unwrap(), token);',
  '}',
];

const SOURCES = [
  { title: 'tokio::time — Rust', url: 'https://docs.rs/tokio/latest/tokio/time/index.html' },
  { title: 'RFC 6749: Refreshing an Access Token', url: 'https://www.rfc-editor.org/rfc/rfc6749' },
  {
    title: 'Retry-After — HTTP | MDN',
    url: 'https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Retry-After',
  },
  { title: 'reqwest::RequestBuilder', url: 'https://docs.rs/reqwest/latest/reqwest/' },
];

/** One call of each kind, in the order the turn makes them; `cwd` is where the session is. */
export function showcaseCalls(cwd: string): ShowcaseCall[] {
  const auth = `${cwd}/src/auth.rs`;
  const test = `${cwd}/tests/token_refresh.rs`;
  const grep = [
    `${cwd}/src/auth.rs:12:pub async fn refresh_token(token: &Token) -> Result<Token> {`,
    `${cwd}/src/auth.rs:48:    let next = refresh_token(&token).await?;`,
    `${cwd}/src/session.rs:88:        session.token = refresh_token(&session.token).await?;`,
    `${cwd}/src/client.rs:41:    if let Err(error) = refresh_token(&self.token).await {`,
  ];
  const glob = ['src/auth.rs', 'src/client.rs', 'src/lib.rs', 'src/session.rs', 'src/store.rs'];
  const query = 'tokio refresh token before expiry';
  const rfc = 'https://www.rfc-editor.org/rfc/rfc6749';
  return [
    {
      key: 'bash',
      tool: 'Bash',
      input: { command: 'cargo test --package auth --color always', description: '跑 auth 的測試' },
      isError: false,
      text: `${plain(TEST_RUN)}\nwarning: unused variable: \`retries\``,
      detail: bashDetail(TEST_RUN, 'warning: unused variable: `retries`'),
    },
    {
      key: 'bash-failed',
      tool: 'Bash',
      input: { command: 'cargo clippy -- -D warnings', description: '檢查警告' },
      isError: true,
      text: 'error: unused variable: `retries`\n  --> src/client.rs:41:9\n\nerror: could not compile `auth` (lib) due to 1 previous error\nExit code 101',
    },
    {
      key: 'edit',
      tool: 'Edit',
      input: {
        file_path: auth,
        old_string: '    if token.is_expired() {\n        return Err(AuthError::Expired);\n    }',
        new_string:
          '    if token.expires_within(REFRESH_MARGIN) {\n        let fresh = refresh(client, &token).await?;\n        store.save(fresh.clone())?;\n        return Ok(fresh);\n    }',
        replace_all: true,
      },
      isError: false,
      text: `The file ${auth} has been updated. All occurrences were replaced.`,
      detail: patchDetail(auth, [hunk(38, 38, AUTH_HUNK_ONE), hunk(112, 120, AUTH_HUNK_TWO)]),
    },
    {
      key: 'write',
      tool: 'Write',
      input: { file_path: test, content: `${NEW_TEST.join('\n')}\n` },
      isError: false,
      text: `File created successfully at: ${test}`,
      detail: patchDetail(
        test,
        [
          hunk(
            0,
            1,
            NEW_TEST.map((line) => `+${line}`),
          ),
        ],
        true,
      ),
    },
    {
      key: 'grep',
      tool: 'Grep',
      input: { pattern: 'refresh_token', output_mode: 'content', '-n': true },
      isError: false,
      text: grep.join('\n'),
    },
    {
      key: 'glob',
      tool: 'Glob',
      input: { pattern: 'src/**/*.rs' },
      isError: false,
      text: glob.map((path) => `${cwd}/${path}`).join('\n'),
    },
    {
      key: 'search',
      tool: 'WebSearch',
      input: { query },
      isError: false,
      text: `Web search results for query: "${query}"\n\n${SOURCES.map((source) => `- ${source.title}`).join('\n')}`,
      detail: sourcesDetail(query, SOURCES),
    },
    {
      key: 'fetch',
      tool: 'WebFetch',
      input: { url: rfc, prompt: '整理 refresh token 的規定' },
      isError: false,
      text: 'Section 6: a client refreshes with grant_type=refresh_token; the server may issue a new refresh token and revoke the old one.',
      detail: fetchDetail(rfc, 200, 18_234),
    },
    {
      key: 'read-image',
      tool: 'Read',
      input: { file_path: `${cwd}/docs/login-flow.png` },
      isError: false,
      text: '',
      detail: imageDetail(SMALL_PNG, SMALL_PNG_BYTES),
    },
    {
      key: 'read-large-image',
      tool: 'Read',
      input: { file_path: `${cwd}/docs/screenshot-full.png` },
      isError: false,
      text: '',
      detail: imageDetail(null, 1_204_331),
    },
  ];
}
