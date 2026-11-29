# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow
[Semantic Versioning](https://semver.org/).

## [0.4.0] - 2026-11-30

### Added
- MCP server (Streamable HTTP, stateless) at POST /mcp: search_entries, get_entry, entry_history,
  recent_changes, whoami; add/modify/delete/unlock behind `allow_writes`.
- Per-request auth through Directory (ACLs, lockout, rate limits), Origin check, no passwords returned.

### Known limits
- No server-sent stream or sessions (GET /mcp is 405); no resources or prompts yet.
- Each call authenticates (one Argon2 hash for Basic logins); prefer the API token for busy clients.
