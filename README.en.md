<p align="center">
  <img src="apps/desktop/public/app-icon.svg" width="128" alt="100mail">
</p>

<h1 align="center">100mail (百邮)</h1>

<p align="center"><a href="README.md">中文</a> · <b>English</b> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a></p>

<p align="center">
  Open-source, local-first email client for Mac / Windows · Unified inbox · Near-instant mail sync · Blocklist and inbox rules · Command line for AI
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-blue" alt="AGPL-3.0"></a>
  <img src="https://img.shields.io/badge/platform-macOS%2011%2B%20%7C%20Windows%2010%2F11-lightgrey" alt="macOS 11+ | Windows 10/11">
  <img src="https://img.shields.io/badge/built%20with-Tauri%202%20%2B%20Rust%20%2B%20React-orange" alt="Tauri 2 + Rust + React">
  <a href="https://prompt2app.dev"><img src="https://img.shields.io/badge/by-Prompt2App-0053ce" alt="Prompt2App"></a>
</p>

<p align="center">
  <img src="screenshots/light.en.png" width="860" alt="100mail light mode">
</p>
<p align="center">
  <img src="screenshots/dark.en.png" width="860" alt="100mail dark mode">
</p>
<p align="center"><sub>Screenshots use built-in demo data; names and email addresses are fictional.</sub></p>

100mail (百邮) is an open-source desktop email client for macOS and Windows. Built with Tauri 2, Rust and React, it is small and starts quickly. It supports common IMAP/SMTP providers such as QQ Mail, NetEase 163/126, Tencent Exmail, Gmail, iCloud and Outlook. All mail stays only on your own computer, with no cloud relay and no usage reporting.

**Keywords**: email client · mail client · macOS mail · Windows mail · IMAP · SMTP · QQ Mail · 163 Mail · Tencent Exmail · Gmail · unified inbox · local-first · open source · Tauri · Rust · React · AI command line · mail app · open source

> ✨ This project was generated online with **[Prompt2App](https://prompt2app.dev)**: describe the software you want in one sentence, and AI writes a complete project and packages it. Want something similar? [Generate one from a sentence →](https://prompt2app.dev/create)

<!-- guide:start -->
## How to use

### Unified inbox
**Many mailboxes, one inbox.** `Inbox` `Pinned` `Archive`

![Unified inbox](screenshots/light.en.png)

QQ, 163, Gmail, iCloud, Outlook and more can all be added. Mail is sorted into Inbox, Pinned, Drafts, Sent and Archive, and you can view just one account.

1. On Mac, download the dmg and drag 100mail into "Applications"; on Windows, just download setup.exe and run it
2. Add mailbox: for QQ, 163 and others, sign in with an authorization code. The add-account page explains how to get one
3. Click an account or category on the left to switch between them

### Dark theme
**Read mail at night without the glare.** `⇧⌘L`

![Dark theme](screenshots/dark.en.png)

Dark and light interfaces, following the system or switched manually. Press ⇧⌘L to switch right away.

1. Press ⇧⌘L to switch between dark and light
2. Or click the moon or sun icon at the bottom left to switch

## More handy features

| Feature | How | Shortcut |
|---|---|---|
| Handle email with the keyboard in one go | In the list, press j and k to select emails up and down, e to archive, r to reply and c to write a new email. All common single keys can be changed in "Settings → Shortcuts". | `j` `k` `e` `r` `c` |
| Search and inbox rules | Press / or ⌘F to search. It supports from:, subject:, has:attachments and more, and common filters can be filled in with one click. Press ! to block a sender; manage the blocklist and inbox rules in Settings. | `/` `⌘F` `!` |
| New mail arrives instantly, with notifications | New mail in the inbox is fetched right away, and you can press ⌘R to fetch immediately. After you close the window it keeps receiving mail in the background, and the Dock icon shows the unread count. | `⌘R` |
| Command palette | Press ⌘K to open the command palette and type a feature name to run it directly. | `⌘K` |
| Interface size | Use shortcuts to zoom the interface in and out, and ⌘0 resets to the default size. | `⌘+` `⌘-` `⌘0` |
| Command line for AI | Comes with a 100mail command, so AI assistants like Claude Code can view, search and send email. It's off by default and can only access the accounts you check. | `Settings` |
| Chinese, English, Japanese, Korean | It follows the system language by default. Press ⌘, to open Settings and switch, and menus, notifications and dates are translated too. | `⌘,` |

## Keyboard shortcuts

| Action | Shortcut |
|---|---|
| Next / Previous email | `j` / `k` |
| Open email | `Return` / `o` |
| Archive | `e` |
| Delete | `#` |
| Block sender | `!` |
| Starred | `s` |
| Pinned | `p` |
| Mark as unread | `u` |
| Remind me later | `h` |
| Reply / Reply all / Forward | `r` / `a` / `f` |
| Write new email | `c` / `⌘N` |
| Search | `/` / `⌘F` |
| Command palette | `⌘K` |
| Fetch now | `⌘R` |
| Print | `⌘P` |
| Send draft | `⌘Return` |
| Switch between dark and light | `⇧⌘L` |
| Show or hide sidebar | `⌥⌘S` |
| Inbox / Pinned / Drafts / Sent / Archive | `⌘1 - ⌘5` |
| Settings | `⌘,` |
| Zoom in / Zoom out / Reset size | `⌘+` / `⌘-` / `⌘0` |
| Close window (keep receiving mail in background) | `⌘W` |
| Quit | `⌘Q` |

<!-- guide:end -->

## Features

**Fast sync, nothing missed**
- **Unified inbox**: the inboxes of all accounts are merged into one view; the sidebar expands each account by category (Inbox, Pinned, Drafts, Sent, Archive).
- **Near-instant sync**: keeps a connection open and checks the inbox every 10 seconds, fetching right away when the server pushes an update. For QQ and NetEase servers where the message count has changed but the new message numbers have not appeared yet, it fetches by sequence number instead of waiting about a minute for them to line up. Mail is fetched again immediately after the computer wakes from sleep.
- **Sync now**: click refresh on the toolbar or right-click an account to sync immediately. A sync that gets stuck is automatically abandoned and retried.
- **New-mail notifications and badges**: system notification banners (multiple messages are combined) and an unread count badge on the Dock (on Windows, the taskbar).
- **Background running**: keeps syncing after the window is closed. On macOS, click the Dock icon to bring the window back; ⌘Q actually quits. On Windows, restore or quit from the system tray icon at the bottom-right of the taskbar.
- **Body prefetch**: bodies of the newest messages in the inbox are downloaded in advance, so the first time you open one there is no wait.

**Handling mail**
- **Archive = done**: hover over a message row and click the ✓ on its left to archive it; undo within 5 seconds. Servers without an archive folder (such as QQ Mail) get an "Archive" folder created on the server automatically.
- **Pin, star, snooze**: pinned messages appear at the top of the list with an orange pin marker. When a snoozed message comes due, it returns to the top of the inbox and is marked unread.
- **Conversation view**: replies are grouped into threads using Message-ID, In-Reply-To and References. A conversation with unread messages shows the whole row as unread.
- **Quick reply**: reply at the bottom of the reading pane without opening a compose window.
- **Context menu**: pin, archive, mark as read/unread, move to folder, star, block sender.
- **Spam**: marking a message as spam asks for confirmation. Messages in Junk or Trash can be moved back to the inbox with one click.

**Filters and rules**
- **Blocklist**: block senders by email address or entire domain, globally or per account. Blocked messages do not reach the inbox, trigger no notifications and are not counted as unread. Depending on your settings, they are moved to Trash / Junk or deleted permanently. Block records are kept, false positives can be restored with one click, and bulk import is supported.
- **Inbox rules**: automatically move new messages to a folder, archive them, mark them as read or move them to Trash, based on sender address, sender domain or subject keywords. Rules can be created quickly from any message.

**Composing and sending**
- Contact autocomplete, Cc/Bcc, rich text, attachments (drag and drop supported), signatures. Replies and forwards include the original attachments.
- Drafts are saved automatically and synced to the server's Drafts folder. Scheduled sending is supported. An optional undo-send window is available (messages are sent immediately by default).

**Reading and search**
- **Safe reading**: HTML emails are sanitized, remote images are not loaded by default, and links open in the system browser.
- **Full-text search**: based on SQLite FTS5, with Chinese support. Supports syntax such as `from:` `to:` `subject:` `has:attachments` `in:` `is:unread` `since:` and `last week`, plus recent searches.
- **Export and print**: copy as Markdown, plain text or mail links; export as .eml, .html or PDF.

**Accounts**
- **One-click authorization**: Gmail uses Google's official OAuth2 (PKCE). For QQ Mail, a "quick authorization code" wizard automatically detects the authorization code on your clipboard.
- **Disabling accounts**: stop fetching mail for an account without deleting it.
- **Authorization codes are stored only in the system keychain** (macOS Keychain / Windows Credential Manager), never in the database or logs.

**Interface**
- Light / dark (neutral charcoal) with one-click switching, following the system. Three interface sizes: small, standard and large.
- Full macOS menu bar (Ctrl shortcuts on Windows), a ⌘K / Ctrl+K command center, and customizable single-key shortcuts (`j/k` to move, `e` to archive, `r` to reply, `c` to compose, `/` to search, ...).
- Sender website icons used as avatars (can be turned off). Interface available in Chinese, English, Japanese and Korean; on first launch it follows the system language.

**Command line for AI agents**
- Includes the command-line tool `100mail`. Install it and choose which accounts it can access under Settings → AI Agents, and AI agents such as Claude Code and Codex, as well as terminals, can view, search and send mail with `accounts`, `list`, `search`, `show`, `send`, `reply`, `archive`, `mark-read`, `sync`, and more. It is off by default; once enabled, it can only access the accounts you select.

## Installation

Download the installer for your platform from [Releases](https://github.com/prompt2app/100mail/releases).

**macOS** (11 or later, Apple silicon)
1. Download `100mail_*_aarch64.dmg`, open it, and drag 100mail into the Applications folder.
2. If the first launch shows a message that the developer cannot be verified, go to System Settings → Privacy & Security and click "Open Anyway".

**Windows** (10 / 11, 64-bit)
1. Download `100mail_*_x64-setup.exe` and run it. It installs for the current user and does not require administrator rights.
2. The installer is not code-signed yet. If "Windows protected your PC" appears, click "More info → Run anyway".
3. After you close the window, 100mail keeps syncing in the background. Open or quit it from the system tray icon at the bottom-right of the taskbar.

## How to Get an Authorization Code

100mail signs in with an **authorization code** (or app-specific password) provided by your email provider, not with your mailbox login password. When you add an account, the instructions for your provider are shown automatically once you enter your email address.

- **QQ Mail**: Web version → Settings → Account → find "POP3/IMAP/SMTP/Exchange/CardDAV/CalDAV service" → enable the IMAP/SMTP service → send an SMS as prompted, then generate an authorization code.
- **163 / 126 / yeah.net**: Web version → Settings → POP3/SMTP/IMAP → enable the IMAP/SMTP service → add an authorization password.
- **Gmail**: One-click authorization (OAuth2) is recommended. It requires a Google Client ID configured as described below; if none is configured, the add-account page shows instructions. If you prefer not to configure one, you can use the older method: turn on 2-Step Verification for your Google account → create an app password on the "App passwords" page → enable IMAP access under Gmail settings → "Forwarding and POP/IMAP", then sign in with the password method when adding the account.
- **QQ Mail**: When adding an account, choose QQ Mail. A step-by-step wizard opens the settings page so you can generate an authorization code. After you copy it, return to 100mail. It automatically detects the code on your clipboard and tests the connection.

Other providers (Tencent Exmail, Alibaba Exmail, Sina, Outlook, iCloud, Yahoo, Foxmail, etc.) also require authorization codes. See the instructions and links on the add-account page for the exact steps. If automatic detection fails, expand "Enter server details manually" and enter the IMAP/SMTP addresses and ports.

## Configuring a Google Client ID

One-click authorization for Gmail requires a Google OAuth client ID. You create it yourself in Google Cloud; it is not provided with 100mail.

**Create a desktop client in Google Cloud**

1. Open the [Google Cloud Console](https://console.cloud.google.com/) and create a new project.
2. Under **APIs & Services → Library**, search for and enable the **Gmail API**.
3. Under **APIs & Services → OAuth consent screen**: choose **External** as the user type, and fill in an app name and email. Under **Scopes**, add `https://mail.google.com/`, `openid`, `.../auth/userinfo.email` and `.../auth/userinfo.profile` (that is, email and profile). Under **Test users**, add the Gmail address you will sign in with.
4. Under **APIs & Services → Credentials → Create credentials → OAuth client ID**, choose **Desktop app** as the application type. After it is created, copy the client ID. If the page also shows a client secret, copy that too. Desktop apps do not need a redirect URI; 100mail uses a random port on the local loopback address.

**Provide the configuration to 100mail (choose one)**

- **Runtime configuration (recommended, no rebuild needed)**: create a file named `oauth.json` in 100mail's data directory:

  ```json
  {"google":{"clientId":"your-client-id.apps.googleusercontent.com","clientSecret":"optional, omit if none"}}
  ```

  Path: `~/Library/Application Support/com.prompt2app.100mail/oauth.json` (Windows: `%APPDATA%\com.prompt2app.100mail\oauth.json`). If the file exists and `clientId` is not empty, it takes priority.

- **Build-time configuration**: set environment variables before packaging, for example
  `P2A_GOOGLE_CLIENT_ID=your-client-id P2A_GOOGLE_CLIENT_SECRET=optional pnpm tauri build --bundles app`.
  Note that these two variables are read at compile time, so you must rebuild after changing them. The build-time values are used only when `oauth.json` does not exist.

After configuring, reopen 100mail. When adding an account, choose Gmail to start one-click authorization. The client ID and secret are used only on your computer and are never written to the database or logs.

**Test mode limitations**

- New Google OAuth apps are in "Testing" by default: only addresses in the "Test users" list (up to 100) can authorize.
- Refresh tokens for apps in testing **expire after 7 days**. When that happens, 100mail prompts you to "re-authorize", and you need to click one-click authorization again on the add-account page.
- For long-term use with no user limits, publish the app as "In production" on the OAuth consent screen. Because it uses the restricted scope `https://mail.google.com/`, publishing usually requires Google's app verification first.

## Privacy

- All mail data is stored only on your computer: on macOS in `~/Library/Application Support/com.prompt2app.100mail/`, and on Windows in `%APPDATA%\com.prompt2app.100mail\` (database `mail.db`, attachment cache `attachments/`).
- 100mail includes no analytics, ads or third-party reporting. The app connects directly only to the mail servers you add. Your feedback text, contact and screenshot are sent to prompt2app.cn only when you press Submit in "Send Feedback".
- Authorization codes are stored only in the macOS Keychain / Windows Credential Manager (service name `com.prompt2app.100mail`), not in the database or logs.
- Deleting an account also deletes its local data and its authorization code in the system keychain.

## Development

Requirements: Rust (stable), Node.js 24, pnpm. On macOS, the Xcode Command Line Tools must also be installed.

```bash
# Install frontend dependencies
cd apps/desktop && pnpm install

# Run Rust unit tests and integration tests (the integration tests include a fake IMAP/SMTP server)
cd ../.. && cargo test --workspace

# Preview the UI in a browser (uses built-in mock data, does not connect to a real mailbox)
cd apps/desktop && pnpm dev     # http://localhost:1430

# Start the desktop app (development mode)
cd apps/desktop && pnpm tauri dev

# Package the .app
cd apps/desktop && pnpm tauri build --bundles app

# Package the Windows installer: on Windows, run pnpm tauri build directly;
# on macOS, cross-compile (requires cargo-xwin, makensis and the x86_64-pc-windows-msvc target)
cd apps/desktop && ./scripts/build-windows.sh
```

Project structure:

```
crates/mail-core/        Pure Rust mail core (IMAP/SMTP, MIME, storage, sync engine), does not depend on Tauri
apps/desktop/src/        React frontend; api.ts is the only backend entry point, and mock.ts is used automatically in the browser
apps/desktop/src-tauri/  Tauri shell that exposes core commands to the frontend; authorization codes are stored in the keychain / Credential Manager
crates/mail-cli/         Command-line tool 100mail (lets AI agents view and send mail)
```

## Known Limitations

- Apart from Gmail, sign-in still uses a password (authorization code). OAuth sign-in for Outlook / Microsoft 365 is not yet supported.
- One-click Gmail authorization requires you to configure your own Google Client ID. In test mode, the refresh token expires after 7 days and requires re-authorization (see above).
- When the interface size changes, some dimensions such as the sidebar width and list row height are still fixed pixel values. At extreme sizes, some spots may truncate and need attention.
- Body search only applies to messages whose bodies have already been downloaded. Unopened messages are searched by subject and sender.
- The attachment cache directory is cleaned up when you open an attachment if it is more than one day old. Otherwise it is not cleaned automatically.
- If there is no local archive folder, archiving first needs to contact the server to create one, so the first archive takes a few extra seconds.
- The Windows version is a preview: the installer is not signed; the taskbar unread count uses overlay icons (1–9, 9+); only an x64 installer is available. The macOS version is Apple silicon only.
- The blocklist matches the From, Sender and Reply-To addresses, so it may block legitimate reply addresses by mistake. Wrongly blocked messages can be restored on the Blocked tab in Settings.

## License

[AGPL-3.0-only](LICENSE)
