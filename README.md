<img src="assets/icon_128.png" align="right" width="128" alt="">

# Claude Reset Bar

A menu bar / system tray icon that shows your Claude and Codex usage limits and **notifies you the moment a limit resets** — so you stop guessing when you can get back to work.

- **Nothing to configure.** It finds existing Claude Code logins and ChatGPT logins managed by Codex CLI.
- **Several accounts at once.** Every Claude Code login on the machine, plus any number of extra accounts added by sessionKey or OAuth token, each on its own row.
- **macOS, Windows, Linux.** One binary per system, no runtime, no installer.

```
● you@example.com
   5h  ■■■■■□□□□□□□  39%   resets in 15m (Mon 11:29)
   7d  ■■■□□□□□□□□□  23%   resets in 5d 13h (Sun 00:59)
   7d  ■□□□□□□□□□□□  4%    Opus only
```

A third kind of row shows up when your plan caps a single model separately — `Opus only`, `Fable only`, whatever the API reports. Those come from the scoped weekly entries, so a new model tier appears without the app needing a change. If your account has no per-model cap, the row is simply absent.

Under those, an account read through a Claude Code login lists the limit resets it still holds, one line per kind: `1 x full reset`, `2 x fable reset`. A full reset clears the weekly limit; one named after a model clears that model's weekly cap. Spent and expired resets are not shown, and an account added with a `setup-token` token shows none, because the usage endpoint that lists them refuses such a token.

Claude usage credits pay for usage beyond the plan's limits. A Claude Code login or a claude.ai session can report the balance, spending and monthly cap, for example `credits  €12.34 left · €3.10 of €40.00 spent this month`. The app reads the prepaid balance separately for the organization selected for a claude.ai session or reported by the current Claude Code profile. If the balance request fails, usage and monthly spending stay visible. A missing amount is never treated as a zero balance. It never treats the unused portion of a monthly cap as prepaid funds. A `setup-token` reports credit status through response headers. To add amounts, [link a session](#credit-amounts-for-a-setup-token).

Each window carries a fill gauge alongside the number, so you can judge how much is left without reading digits, and compare accounts at a glance. Any usage at all lights the first cell, so "barely used" never looks like "untouched".

## Install

Grab the package for your system from [Releases](../../releases).

**macOS** — unzip and drag `Claude Reset Bar.app` into `/Applications`, then open it. The release notes indicate whether the signed app has an Apple notarization ticket.

**Windows** — unzip and run `claude-reset-bar.exe`. SmartScreen will warn about an unknown publisher (no code signature): *More info* → *Run anyway*.

**Linux** — unzip and run the binary. The package ships `claude-reset-bar.desktop` and an icon; copy them into `~/.local/share/applications/` and `~/.local/share/icons/` for a launcher entry. On GNOME the system tray needs the [AppIndicator extension](https://extensions.gnome.org/extension/615/appindicator-support/).

### Start on login

- **macOS** — *System Settings → General → Login Items* → add the app.
- **Windows** — `Win+R`, `shell:startup`, drop a shortcut to the `.exe` in there.
- **Linux** — copy `claude-reset-bar.desktop` into `~/.config/autostart/`.

## macOS panel

A green check marks a local login. When a saved Claude credential matches a local login, both share a card. In **Manage accounts…**, use **… → Claude Code** on the saved credential to manage the local login. A dash means no active window. The bars show usage, with orange at 80% and red at 95%. The arrow refreshes the readings. The **•••** menu contains the menu bar account selector, language, configuration file and Quit. Launch with `CLAUDE_RESET_BAR_CLASSIC=1` to use the classic menu.

### Claude API and OpenAI API balances

In **Manage accounts…**, click **…** on a Claude Code login, Claude session, OAuth token or Codex profile. Choose one of these actions:

- **Assign main … API session** moves the existing provider balance onto that account’s card. The main session can be assigned to one account at a time. Unlink it to make it available again.
- **Add separate … API login…** opens a dedicated sign-in for this account. Repeat for each additional account. Each login uses its own WebKit data store. Confirm the organization on the billing page yourself. The app does not match accounts by email.
- **Unlink … API** removes the association. For a separate login this also clears its local billing session. **API links** lists all associations, including previous Codex sign-ins.

Sign in to [Claude Console billing](https://platform.claude.com/settings/billing) or OpenAI billing. If sign-in lands on another page, click **Balance**. The window closes after a successful read. Click the USD amount to refresh it, or use **••• → API billing** to manage a specific session. Subscription credits remain distinct from the API balance. When Claude Console shows promotional credit available, the card displays it separately from purchased funds. Promotional credits may be restricted to specific products.

Renaming a manually added account keeps its link. Replacing the key or removing that account unlinks billing and clears any dedicated login. A Codex profile that switches users only shows the link for the current identity. The configuration stores identifiers in `billing_links`. It never contains WebKit cookies.

This optional feature reads the visible USD credit balance on the billing page. It does not use a private billing API, import browser cookies or require an API key. WebKit keeps each provider’s login separate. On macOS 13, separate logins and the Claude Console session last until the app quits. On newer systems it persists across launches. **Disconnect and clear session** removes the local website data and stops polling. If sign-in requires an external browser, the page layout changes or the account cannot view billing, the panel may be unable to display a balance. No amount is estimated from spending.

Run `node rust/macos/balance.test.js` to check the billing parser against local examples.

## Codex

Install Codex CLI and sign in with ChatGPT using `codex login`. The app checks `~/.codex` and a separate `CODEX_HOME` if set. It asks the local [Codex app server](https://developers.openai.com/codex/app-server/) for the account and its rate limits. The CLI manages authentication. The bar stores no Codex tokens, sends no prompts and never spends a reset credit. API-key sessions do not expose ChatGPT plan limits.

Choose the profile under **Menu bar shows** to display its weekly percentage, or the available window if there is no weekly limit. The menu shows the plan, workspace, usage gauges, reset times, additional model limits, available resets, credits and individual spending cap when reported. Credit balances are in Codex credits. A missing reset time leaves the percentage visible without a countdown.

To monitor another login, open **Add account… → Codex**, give the profile a name and enter the absolute path to a trusted, signed-in `CODEX_HOME` directory. **Hide** stops polling that profile. **Show** resumes it. On macOS open **… → Remove account…** (in the classic window, right-click **Hide** or **Show** and choose **Remove**) to detach a manually added profile. Its files stay on disk.

The same settings can be edited in `~/.config/claude-reset/config.json`. Set `codex_binary` only if automatic detection misses the CLI. Use the absolute path of a trusted native executable.

```json
{
  "codex_profiles": { "Work": "/Users/me/.codex-work" },
  "menu_bar_account": "Codex · Work",
  "menu_bar_account_kind": "codex",
  "hidden_codex": ["Codex"]
}
```

Run `claude-reset-bar --once --codex` to check visible Codex profiles without polling Claude. Exit status 1 means no visible profile or a failed read.

## Z.ai Coding Plan

Choose **Add account… → Z.ai**, give the account a unique name and paste your global Z.ai API key. The app verifies access to the plan before saving the key. On macOS, the key goes into Keychain. Use the account’s **…** menu to rename it, replace its key or remove it.

The app reads `https://api.z.ai/api/monitor/usage/quota/limit` on the normal refresh schedule. The panel shows the reported 5-hour, weekly and MCP usage percentages, with reset times when available. Choose the account in **Menu bar shows** to follow weekly usage, falling back to the 5-hour window. The monitor endpoint is undocumented and its response may change.

## Vast.ai and OpenRouter

Select **Add account…**, choose a provider and enter a unique name and key. On macOS, the app verifies the key and stores it in Keychain. Select an account in **Menu bar shows** to display its USD amount.

- **Vast.ai** shows available credits from the `credit` field, falling back to `balance` when credit is missing. A distinct nonzero balance appears separately. The app reads [the current user endpoint](https://docs.vast.ai/api-reference/accounts/show-user). The key needs read access to that account.
- **OpenRouter** uses a [Management Key](https://openrouter.ai/docs/api/api-reference/credits/get-remaining-credits) for account credit balance and total usage. With a [regular API key](https://openrouter.ai/docs/api/reference/limits), the app shows that key’s remaining spending limit and monthly usage when available. For an uncapped key it shows total spending.

## Where Claude data comes from

In this order:

1. **The OAuth tokens Claude Code stored.** On Windows and Linux they live in `~/.claude/.credentials.json` (plus `$CLAUDE_CONFIG_DIR` and any `~/.claude-<name>` profile); on macOS in the Keychain (`Claude Code-credentials`, one item per profile). Each live token queries `api.anthropic.com/api/oauth/usage`. You supply nothing.
2. **Extra accounts via `sessionKey` or an OAuth token** — optional, for accounts you are not signed into in Claude Code.

The token is only ever read. The app **does not use the refresh token** — refreshing it itself would invalidate Claude Code's session. If the token expires, just run Claude Code; the new one is picked up on the next poll.

Nothing leaves your machine beyond the requests to `api.anthropic.com` and `claude.ai`.

## Which account the menu bar shows

The figure next to the icon follows the account signed into Claude Code and shows its weekly limit (the 5-hour window only when the API reports no weekly one), with the time until it frees up once it reaches 100%. In the menu, the accounts Claude Code is signed into come first, under a "Signed in" heading and a rule that sets them apart from the rest. The **Menu bar shows** submenu switches it to another account or to the most used one. The choice is stored as `"menu_bar_account"` in the config (`"*most-used"` for the most used account; leave it out for the default), with `"menu_bar_account_kind"` (`claude_code`, `codex`, `token` or `session_key`) telling apart a key and a login of the same name, which is also how the portable build is set. A chosen account that cannot be read at the moment falls back to the Claude Code account, and with no Claude Code login the most used account stands in.

## Interface language

English and Polish, switchable from the **Language** submenu. Without an explicit setting the app follows your system locale and falls back to English. The choice is stored as `"language"` in the config file, so you can also set it by hand:

```json
{ "language": "pl" }
```

Use `"auto"` to go back to following the system locale.

## Several accounts

There are three ways to get a Claude account on screen, and they mix freely.

**1. Sign into it in Claude Code.** Every Claude Code login on the machine gets its own row, named by its email. If you keep several profiles — separate `CLAUDE_CONFIG_DIR` directories, each signed into a different account — all of them show up live. An expired token belongs to a profile you have not used lately; it is skipped until Claude Code refreshes it.

Switching accounts with `/login` replaces a login: Claude Code keeps one token per profile, so the previous account can no longer be polled. Rather than dropping its row, the app keeps the last reading it got, marked with the time it was taken:

```
● new@example.com
   5h  ■□□□□□□□□□□□  2%    resets in 4h 47m (Mon 16:29)

○ old@example.com   · last seen 12:03
   5h  ■■■■■□□□□□□□  40%   resets in 2h 14m (Mon 14:03)
```

The countdown on a snapshot row stays truthful, because `resets_at` does not move until the window actually resets — so you can still see when the other account frees up. Nothing refreshes it though, and no reset notification will arrive for it. Sign back into that account, or add it by one of the ways below, and the row goes live again. Snapshots live in memory only; restarting the app forgets them.

**2. Add it with a `sessionKey`.** Find it in DevTools → *Application* → *Cookies* → `claude.ai` → `sessionKey`.

**3. Add it with an OAuth token.** Run `claude setup-token` while signed into that account and paste the `sk-ant-oat…` token it prints. Such a token only carries the inference scope: the usage endpoint refuses it and the account's email cannot be read, so give it a name. The app then reads the limits from the headers of a one-token request instead — a few dozen tokens of that account per poll. The request goes to Fable, because only a response from the capped model reports its weekly cap, so those tokens count against the Fable limit; an account that cannot use Fable is asked on the smallest model and shows no per-model line. The token is checked this way before it is saved.

On macOS, **Manage accounts…** groups local logins and manually added accounts separately. Usage bars show the latest limits. The **…** menu next to a manually added Claude account lets you rename it, replace its key or remove it with confirmation.

- **Add account…** opens a form. For Claude, enter a sessionKey and a name, or paste an OAuth token and optionally enter a name. The default name for a token is the account email. The app checks the key before saving it.
- **Rename** moves the stored key along with the name.
- **Replace key** keeps the old key if validation fails. The field masks the new key.
- **Remove account** deletes the saved Claude account and its key.

In the classic window, double-click a name or key to edit it and press Return to save. Click **Remove** twice to confirm deletion.

- **Hide / Show** — Claude Code logins belong to Claude Code, so their key cannot be changed or deleted here: that would sign Claude Code out. They can be hidden from the menu instead (`hidden_logins` in the config) and shown again from the same window.

### Credit amounts for a setup-token

1. Open **Add account… → Claude**. Add the claude.ai `sessionKey` for the same account under a distinct name such as `Work web`. A session cookie grants account access. Keep it private and enter it only in the local app.
2. If the session belongs to several organizations, select the one that issued your token. Check both the name and organization ID. For an existing session saved with the wrong organization, replace the key to choose again.
3. On the token's row, open **Credits** and select `Work web`. Select **Token only** to unlink it.

The token keeps reporting limits and credit status. The bar reuses the linked session's usage request and identifies the source beside the amounts. Both rows remain visible. If the session expires or the organization withholds amounts, the token's limits remain available. The app cannot verify which team issued a setup-token, so it only links accounts explicitly. Renaming a session keeps the link. Removing it or replacing either key clears the link.

For manual configuration, set `"credits_session": "Work web"` on the token's entry in `oauth_accounts`. The value must match the session name in `accounts`. The app understands both `spend` and the [older extra_usage response](https://github.com/anthropics/claude-code/issues/34348). A session may expose a member's spending limit while the shared balance remains visible only under [Organization settings → Usage](https://support.claude.com/en/articles/12005970-manage-usage-credits-for-team-and-seat-based-enterprise-plans). [Claude API credits](https://support.claude.com/en/articles/11845131-use-claude-code-with-your-team-or-enterprise-plan) are separate. Do not paste a Console API key into the session field.

### Where added keys are kept

On macOS a key you add goes into the login Keychain (service `ClaudeResetBar`, account `sessionKey:<name>` or `token:<name>`), not into the config file. The config only names the account and marks it `"keychain": true`. A key that is still written in plain text in the config, for example a hand-written entry, is moved into the Keychain on the next poll and blanked in the file. Such an entry no longer carries its key, so the claude-reset CLI cannot use it any more.

On Windows a key added in the window goes into Credential Manager, on Linux into the Secret Service (GNOME Keyring, KWallet), under the same names. If the system has no such store the key stays in the config file (readable only by you, `0600`). A hand-written key is left in the file on these systems.

The config can also be edited by hand; the menu has an entry that opens it. It lives in `~/.config/claude-reset/config.json`, and its `accounts` list keeps the format of the [claude-reset](https://github.com/nazarli-shabnam/claude-reset) CLI:

```json
{
  "accounts": [
    { "name": "second-account", "session_key": "sk-ant-sid..." }
  ],
  "oauth_accounts": [
    { "name": "third-account", "token": "sk-ant-oat01-..." }
  ],
  "check_interval_minutes": 15,
  "language": "en"
}
```

For a session with one organization, the next poll fills in a missing `org_id`. With several organizations, specify `org_id` in the session entry or select the organization when adding the key in the window.

An account added by key may carry the same name as a Claude Code login (its email). Unless explicitly linked for credits, while Claude Code is signed into that account, the key is not polled and the menu shows the login only; the accounts window lists the key as the same account as the login. Once Claude Code is signed into another account, or the login is hidden, the key shows up in the menu with its own limits. A key under a different name always shows up as an account of its own (a token from `claude setup-token` cannot read its email, so its name is what tells).

## How reset detection works

On every poll the `resets_at` timestamp is compared with the previous one. A jump forward of more than an hour means the window reset, and that fires a notification. For Codex windows of an hour or less, a shift of at least half the window triggers the notification.

- The first reading after startup only records a baseline and never notifies. A reset that happened while the app was closed therefore does not produce a notification — but the current percentage is visible immediately.
- A date before 2020 (the API sometimes returns the epoch) is discarded so it cannot poison the comparison.
- Polling runs every 15 minutes; once a remembered reset time passes, the app follows up within a minute. Each timestamp triggers that exactly once, so there is no endless polling.

## Building from source

The app is written in Rust and lives in `rust/`: AppKit and WebKit for the macOS panel, `tray-icon` for the Windows and classic macOS tray, `ksni` on Linux, `egui` for the accounts window, `keyring` for the system key store, `ureq` and `rayon` for polling.

```bash
./build.sh                     # macOS → "build/Claude Reset Bar.app" (signed when a Developer ID is present)
cd rust && ./build.sh          # bare binary for the current system → rust/build/
cd rust && ./build.sh --all    # plus Windows and Linux
./release.sh v1.0.0            # release packages → dist/
```

Requirements: a Rust toolchain; the macOS bundle also needs the Xcode Command Line Tools, and is universal when both Apple targets are installed (`rustup target add aarch64-apple-darwin x86_64-apple-darwin`). `--all` cross-compiles Windows and Linux from any system with zig as the linker (`brew install zig`, `cargo install cargo-zigbuild`), so it needs neither a Windows SDK nor a Linux sysroot. The Linux binary speaks the tray protocol over D-Bus itself and links against nothing but libc.

A poll reads all accounts in parallel (`rayon`), so a poll takes as long as its slowest account, not the sum of them.

The build runs a self-check (`--test`): reset detection, duration formatting, icon generation, language resolution, config parsing. `--notify` checks whether notifications get through on a given system without waiting for a real reset. `--once` reads every account once and prints the menu rows without starting the tray. `--icons <dir>` regenerates the icon set.

## Credits

The reset-detection logic comes from [claude-reset](https://github.com/nazarli-shabnam/claude-reset), a CLI that does the same job with Slack notifications. This project moves it into the menu bar and adds the path that needs no `sessionKey`.

## License

MIT — see [LICENSE](LICENSE).

An independent project, not affiliated with Anthropic. It relies on undocumented endpoints that may stop working without notice.
