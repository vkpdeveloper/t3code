# Remote environments

Verify environment identity before sending credentials. Routes and repository matches are hints.
Never downgrade HTTPS or fall back to loopback. Changing the route set revokes PR routing trust.
Reordering preserves it. Keep [identity repair state](../../apps/server/src/environment/ServerEnvironment.ts)
across competing initializers.

## Peer links

- [Peer calls](../../apps/server/src/peer/PeerLinks.ts) intersect `T3-Mode-Limit` with the target's grant.
  Namespace retry keys by caller because callers share one target session.
- Below Full access, preserve [linkOrigin](../../apps/server/src/mcp/linkOrigin.ts) through forks,
  children and spawns. Only same-origin threads may be changed. No project, settings, schedule
  or link changes. Skip setup and layout commands. Refuse launches requiring a layout.
  Even Full access needs [layout approval](04_environment-auth.md#non-standard-principals).
- Links call one way, so the linking side pulls replies. A bot here asks a bot there with
  `bot_peer_message` and collects the answer with `bot_peer_answer`
  ([`RemoteBots`](../../apps/server/src/peer/RemoteBots.ts)). Waking a bot there needs Full access,
  since bots run in it. `bot_linked_deliveries` keeps what is owed until the other side confirms it.
  A wake keeps one id across retries and the receiving side takes each id once.
- A lookup that names no environment (`McpToolAccess.looksAcrossLinks`) asks every link at once
  with a short timeout and names those that did not answer. Work a link started asks none, so a
  lookup never travels back over the link it came from.
- A bot watches a linked thread over the relay stream. Timed reads only cover a link that is down.
  Answering that thread's approvals, questions and secret cards needs Full access. The bot's own
  machine checks that it watches the thread and logs the answer.
- Keep thread relay read-only. Only Full access can mint client pairing on the target.
  Enforce it there. Keep pairing human-triggered and check every delegated scope for new links.

## Route traps

- Hosted pairing keeps the secret in the fragment and strips it from history.
- Chromium ignores PAC for loopback. Remote previews need fixed SOCKS5, renderer-issued media
  tickets per connection and no direct fallback. Tunnel loopback only, never link-local.
  Both listeners must verify the local OS user on Linux and macOS. Windows lacks that check.
- [SSH cleanup](../../packages/ssh/src/tunnel.ts) stops only servers it launched.
  Negotiate capabilities across versions. See [updates](07_server-updates.md).
