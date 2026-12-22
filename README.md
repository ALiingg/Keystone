# Keystone

Pure-Rust + GPUI (Windows 11 Fluent / Argus-inspired) Database & SSH Credential Vault, Workbench, and Native MCP Server.

## Highlights

- **Zero-Plaintext Credential Vault (`keystone-vault`)**
  - Passwords, key passphrases, and secrets are encrypted at rest with **Windows DPAPI** (`CryptProtectData` / `CryptUnprotectData`, CurrentUser scope).
  - Non-destructive read-only importers for `~/.ssh/config`, `~/.ai-ssh/hosts.json`, and `~/.server-use/servers.yaml`.
- **4 Database Engines + Transparent SSH Tunneling (`keystone-db`)**
  - **MySQL / MariaDB** (`mysql_async`), **PostgreSQL** (`tokio-postgres` + `rustls`), **SQLite** (`rusqlite`), and **Redis** (`redis` + `rustls`).
  - Automatically establishes and reuses local TCP SSH tunnels when a database profile specifies a JumpHost / Bastion alias.
- **Pure-Rust SSH, PTY Bastion, SFTP & Port Forwarding (`keystone-ssh`)**
  - Built on `russh` + `russh-sftp` (zero OpenSSL / `libssh2` native link headaches).
  - Supports password / keyboard-interactive / private-key auth, multi-hop `ProxyJump`, bastion PTY shell execution fallback, SFTP browser/editor, local port forwarding with live traffic stats, built-in `vte` interactive terminal tab, and one-click external Windows Terminal launch.
- **Policy-Gated Native MCP Server (`keystone-mcp` & `keystone-policy` & `keystone-ipc`)**
  - Run `keystone.exe --mcp` over `stdio` JSON-RPC 2.0 (works out of the box with Antigravity, DeepSeek Harness, Claude Code, and Codex).
  - AI clients reference connections **strictly by alias** — secrets never enter MCP arguments, responses, or audit logs.
  - Per-connection MCP policies (`disabled`, `read_only`, `confirm_writes`, `confirm_high_risk`), SQL AST risk analysis (`sqlparser`), Redis & Shell risk classification, automatic output/row truncation, and live GUI approval prompts over authenticated local IPC.
- **Argus-Inspired GPUI Interface (`src-gpui`)**
  - Built with `gpui-kit 0.13.0`, featuring Windows 11 Fluent Light/Dark themes, gliding navigation indicator, collapsible sidebar & inspector drawers, `IconMotions` hover micro-interactions, Fluent progress sweep bars, breathing status dots, and reduced-motion support.

## Build & Run (Windows)

```powershell
# Debug build & run
powershell -ExecutionPolicy Bypass -File .\build.ps1 -Run

# Release build
powershell -ExecutionPolicy Bypass -File .\build.ps1 -Release

# Run tests across all crates
cargo test --workspace
```

## MCP Configuration (`--mcp`)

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
