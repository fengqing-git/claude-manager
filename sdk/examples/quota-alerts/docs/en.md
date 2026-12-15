# Quota Alerts

Sends you a system notification when an account’s Claude Code usage nears its limit: once at 80%, and again at 95%.

## What it does

- Checks each account’s 5-hour and weekly usage every 5 minutes, as Claude Code in that account last reported it. Checking never starts an account that’s stopped.
- When a window passes 80%, and again when it passes 95%, it sends a system notification such as “Work has used 85% of its 5-hour usage; it resets in about 2 hr 10 min”.
- You get one notification per threshold in each window; after the window resets, you can get it again. It remembers what it has sent, so restarting the app doesn’t repeat a notification.
- Right after you install it, it sends one notification to say it’s on, with the highest usage it finds.

## Permissions

- Read accounts (`accounts.read`): to list your accounts and read each one’s usage.
- Notifications (`notify`): to send system notifications.

## Good to know

- The thresholds are fixed at 80% and 95%, and it checks every 5 minutes.
- Every check is written to the plugin’s log, which you can read in the app.
- Notifications use the app’s language: 繁體中文, 简体中文, English or 日本語.
- It doesn’t use the network; nothing leaves your computer. All it keeps is a note of which notifications it has sent, in the plugin’s own storage, and that goes away with the plugin.
- It’s also one of the examples that come with the plugin SDK, written in Rust, so its source is there to learn from.
