# Providers

## Choose the integration shape

Generic [ACP](../user/providers-acp.md) follows the spec. No per-agent branches, private APIs or
vendor credential and history readers. Report violations upstream with a minimal transcript and
spec section. Fix misleading T3 permission claims here.

A dedicated driver needs explicit maintainer approval. Precedent grants no exception.
Reserve [ACP flavors](../../packages/provider-acp) for first-party extensions and native
[adapters](../../packages/provider-core/src/server/ProviderAdapter.ts) for non-ACP protocols.
Use `ProviderHost` instead of importing the server. Keep client exports browser and mobile safe.

## Review boundaries

- Isolate caches, sessions and credentials by instance. Strip unconfigured ambient credentials.
  Scope native IDs to session and thread. Route late updates by subagent. Never settle its parent.
- Pass the thread's authenticated T3 MCP server to the provider. Keep turns running if it's unreachable.
- [Shared processes](../../packages/provider-acp/src/server/SharedAcpProcess.ts) must isolate cwd,
  MCP credentials, cancellation and cleanup. Never put thread credentials in shared env.
  Give `agy` a private process for MCP commands because it keeps them alive past session close.
- Expose only permission modes the provider enforces natively. Never emulate a mode by
  auto-answering approvals. Fall back to Supervised if a saved mode disappears.
  Preserve native option IDs and always allow users to decline.
- Advertise only supported capabilities. Plan mode requires plan cards.
  Wait for advertised options. `Default` clears model selection.
- Keep probes passive. Never start MCP, hooks or login in background checks. Update only proven
  installer-owned binaries. Keep uploads outside the workspace.
- Gate Stop on the provider's turn-start signal. Settle pending tools, subagents and requests
  on every exit. Check pending work and listening servers before recycling a process.
- Report quota and rate limits as `usage_limit` with the reset time when known.
- Browser Use (`browser_use_*`) and Computer Use (the `cua-driver` MCP server) are T3's and work
  the same for every model. Adapters turn off a provider's own equivalents in every thread. Codex's
  come from plugins its desktop app installs in the shared `CODEX_HOME`. Its `computer_use` and
  `browser_use` flags gate only that app, so turning those off alone changes nothing.
- [Drift](../../apps/server/src/drift/DriftService.ts) runs adapter sessions with no thread,
  projection or orchestration. Never look a session's thread up in projections. Its MCP credential
  holds only the `drift` capability, and `McpHttpServer` lists it Drift's tools and no others.
- Bump `updatedAt` on every [manifest](../../apps/server/src/provider/model-manifest.json) edit.
  Replay real recordings through orchestration. Register every adapter in `adapterContract`.
