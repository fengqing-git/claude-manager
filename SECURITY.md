# Security policy

## Report a vulnerability

Please report security vulnerabilities privately, through GitHub's private vulnerability
reporting: open this repository's **Security** tab and choose **Report a vulnerability**, or go
straight to <https://github.com/zoefix/claude-manager/security/advisories/new>.

Don't report vulnerabilities in public issues, discussions or pull requests.

A useful report includes:

- the Claude Manager version and platform (macOS or Windows, and the system version);
- what an attacker can do, and from where (another account's sandbox, a web page in an account
  browser, the network, another user on the same computer, and so on);
- steps to reproduce it, or a proof of concept.

## Scope

- **In scope**: everything in this repository, including the desktop app, the background service,
  the `cm` command line tool, the programs that run inside each account's Linux, the browser core
  changes in `scripts/browser/`, and the build and release scripts.
- **The account service** at `cmc.moe` isn't part of this repository, but you can report problems
  with it the same way.
- **Third-party components** such as Chromium, QEMU, Xray-core or Claude Code: please report
  those to their own projects. If the way Claude Manager uses or configures one of them makes a
  problem worse, or exploitable when it otherwise wouldn't be, report that here.

## Supported versions

Security fixes go into the latest release only. The app checks for new versions and installs
them from inside the app, after verifying their signature.
