# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Changed

- Requires talaan-store-redb 0.4.4 and talaan-core 0.4.23 (index keys follow the matching rules).

### Changed
- crates.io metadata: homepage and categories; the README's install line says the minor version, so it can't go
  stale.

## [0.4.1] - 2026-12-01

### Security
- **talaan-core 0.4.7** (GHSA-g898-9h32-wpw2, High): a `search_entries` filter on `userPassword` no longer matches
  anything, so the tool can't be used to read password hashes a character at a time. A regression test covers every
  filter type, `userPassword;x`, a user and the API token, now and with `as_of`.

### Changed
- talaan-core and talaan-store-redb come from crates.io (they were git tags), so the crate builds with one
  talaan-core.

## [0.4.0] - 2026-11-30

### Added
- MCP server (Streamable HTTP, stateless) at POST /mcp: search_entries, get_entry, entry_history,
  recent_changes, whoami; add/modify/delete/unlock behind `allow_writes`.
- Per-request auth through Directory (ACLs, lockout, rate limits), Origin check, no passwords returned.

### Known limits
- No server-sent stream or sessions (GET /mcp is 405); no resources or prompts yet.
- Each call authenticates (one Argon2 hash for Basic logins); prefer the API token for busy clients.
