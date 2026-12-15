# Account Activity

Tells you with a system notification when an account starts running, stops or can’t start, and keeps a live list of recent changes in the sidebar.

## What it does

- Follows your accounts as they change: an account finishes starting and is running, stops, can’t start (with the reason), is added or is deleted.
- Writes every change to the plugin’s log, which you can read in the app.
- Sends a system notification for the changes that matter most: an account is running, has stopped or couldn’t start.
- Adds an Account activity page to the sidebar that lists recent changes (time, account and what happened), newest first, updated as they happen; you can narrow it to the accounts that couldn’t start.

## Permissions

- Read accounts (`accounts.read`): to hear about account changes and read account names.
- Notifications (`notify`): to send system notifications.
- Interface (`ui`): to send the changes to its page in the sidebar.

## Good to know

- Notifications and the page use the app’s language: 繁體中文, 简体中文, English or 日本語.
- It doesn’t use the network; nothing leaves your computer.
- It’s also one of the examples that come with the plugin SDK, written in TypeScript, so its source is there to learn from.
