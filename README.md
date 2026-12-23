<div align="center">
  <img src="resources/icons/icon-256.png" alt="Keystone Icon" width="112" height="112" />
  <h1>Keystone</h1>
  <p><strong>Pure-Rust + GPUI (Windows 11 Fluent / Argus-inspired) Database &amp; SSH Credential Vault, Interactive Terminal, Multi-Tab DB Studio, and Native MCP Server.</strong></p>
</div>

---

## Highlights

- **Zero-Plaintext Windows Credential Vault (`keystone-vault`)**
  - Passwords, key passphrases, and secrets are encrypted at rest via **Windows DPAPI** (`CryptProtectData` / `CryptUnprotectData`, CurrentUser scope) inside `%APPDATA%\Keystone\vault.db`.
  - Non-destructive read-only importers for `~/.ssh/config`, `~/.ai-ssh/hosts.json`, and `~/.server-use/servers.yaml`.
  - Unified **Vaults** asset manager with **Table / Card Grid** view modes, Favorites pinning, tag filters, batch concurrent latency ping, double-click launch, and right-click context menus.

- **Termius-Grade Interactive SSH Terminal, SFTP & Port Forwarding (`keystone-ssh` + `src-gpui`)**
  - Built in pure Rust on `russh` + `russh-sftp` + `vt100` (zero OpenSSL / `libssh2` native link headaches).
  - Full-bleed **single-pass `StyledText` VT100/xterm-256color** terminal tabs with 0ms coalesced PTY streaming, dynamic remote PTY resize, mouse drag / double-click word / triple-click line selection, copy-on-select, bracketed paste, 3,000-line scrollback, and 7 persisted Termius-style themes (default `Night Owl`) with harmonized titlebar chrome.
  - Supports password / keyboard-interactive / private-key auth, multi-hop `ProxyJump`, bastion PTY fallback, auto-focused password prompt, full-bleed SFTP browser/editor tabs, local TCP port forwarding with live traffic stats, and one-click external Windows Terminal launch.

- **Multi-Tab Database Studio + Transparent SSH Tunneling (`keystone-db`)**
  - Supports **MySQL / MariaDB** (`mysql_async`), **PostgreSQL** (`tokio-postgres` + `rustls`), **SQLite** (`rusqlite` bundled), and **Redis** (`redis` + `rustls`).
  - Automatically establishes and reuses local TCP SSH tunnels when a database profile specifies a JumpHost / Bastion alias.
  - Open multiple database connections simultaneously as top-level tabs; 1-click table schema + `LIMIT 100` preview, `Ctrl+Enter` execution, inline result search filter, double-click cell copy, row JSON copy, and CSV export.

- **Policy-Gated Native MCP Server (`keystone-mcp` + `keystone-policy` + `keystone-ipc`)**
  - Run `keystone.exe --mcp` over `stdio` JSON-RPC 2.0 (12 tools; works out of the box with **Antigravity**, **DeepSeek Harness**, **Claude Code**, and **Codex**, with zero CMD console window pop-up).
  - AI clients reference connections **strictly by alias** — credentials never enter MCP arguments, responses, or audit logs.
  - Per-connection MCP policies (`disabled`, `read_only`, `confirm_writes`, `confirm_high_risk`), SQL AST risk analysis (`sqlparser`), Redis & Shell risk classification, automatic secret redaction & output/row truncation, and live GUI approval prompts over authenticated local IPC.

- **Windows 11 Fluent / Argus-Inspired GPUI Shell (`src-gpui`)**
  - Custom 40px Windows 11 top tab titlebar with native caption buttons (`WindowControlArea::Min/Max/Close/Drag`), unified Windows 11 Fluent Accent Blue button styling, Light/Dark theme switching, `Ctrl+K` global Spotlight command palette, global tab shortcuts (`Ctrl+Tab`, `Ctrl+1..9`, `Ctrl+W`, `Esc`), gliding sidebar indicator, animated drawers, and `IconMotions` micro-interactions.

- **Windows NSIS Installer & Built-in Auto-Updater (`packaging/windows/keystone.nsi` + `updater.rs`)**
  - Compact LZMA Windows Setup (`Keystone_<version>_x64-setup.exe`) with zero-UAC per-user install (`%LOCALAPPDATA%\Programs\Keystone`), Start Menu / Desktop shortcuts, and Apps & Features uninstaller (preserving `%APPDATA%\Keystone\vault.db`).
  - Automatic GitHub Releases update check (`latest.json` + API fallback), optional mirror proxy prefix, streaming HTTPS progress, mandatory **SHA-256** verification, and 1-click silent upgrade & relaunch (works for both Installed and Portable modes!).

## Download

Grab the Windows Installer (`Keystone_*_x64-setup.exe`) or Portable ZIP from [**GitHub Releases**](https://github.com/ALiingg/Keystone/releases).

## Build & Package (Windows)

Requires Rust (`x86_64-pc-windows-gnu` or MSVC), `windres` (from MSYS2 UCRT64 on GNU targets), and NSIS 3.x (for compiling the setup installer).

```powershell
# Run tests across all workspace crates
cargo test --workspace

# Debug build & run
powershell -ExecutionPolicy Bypass -File .\build.ps1 -Run

# Build Release + NSIS Installer + Portable ZIP + latest.json
powershell -ExecutionPolicy Bypass -File .\scripts\package-release.ps1
```

## MCP Configuration (`--mcp`)

### Antigravity / Claude Code

```json
{
  "mcpServers": {
    "keystone": {
      "command": "C:\\path\\to\\keystone.exe",
      "args": ["--mcp"]
    }
  }
}
```

### Codex (`config.toml`)

```toml
[mcp_servers.keystone]
command = "C:\\path\\to\\keystone.exe"
args = ["--mcp"]
```

### DeepSeek Harness

```yaml
- insert:
    - id: mcp-keystone
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: keystone
        transport: stdio
        command: 'C:\path\to\keystone.exe'
        args:
          - '--mcp'
```
