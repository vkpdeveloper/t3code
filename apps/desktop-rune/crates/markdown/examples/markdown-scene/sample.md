# Rewriting the sync engine

The queue drains in **one pass** now, so _nothing_ is sent twice. See `src/sync/queue.ts:42`, the ~~old~~ new [notes](docs/sync.md) and `flushQueue()`. Upstream talks about it in [the RFC](https://github.com/pingdotgg/t3code/pull/412) and on [Wikipedia](<https://en.wikipedia.org/wiki/Queue_(abstract_data_type)>).[^why]

## What changed

1. Reads are batched
   - by thread
   - by project, with a line that is long enough to wrap onto a second row so the hanging indent can be checked at a narrow width
     - and a third level
2. Writes are ordered

- [x] Drop the lock
- [ ] Remove `src/sync/legacy.rs`

### A table

| File                 | Before | After | Notes              |
| :------------------- | -----: | ----: | ------------------ |
| `src/sync/queue.ts`  | 412 ms | 38 ms | Drains in one pass |
| `src/sync/socket.ts` |  96 ms | 91 ms | Mostly **network** |
| `src/store/index.ts` |  18 ms | 17 ms | Unchanged          |

> A quote keeps its own rule,
> and can hold `code` as well.

```ts title="src/sync/queue.ts"
export async function drain(queue: Queue) {
  // Everything that waited goes out together, in the order it was written, which is what the server expects.
  for (const batch of queue.batches()) await send(batch, { retry: 3 });
}
```

```bash
pnpm test --filter sync
```

```diff
-const LIMIT = 10;
+const LIMIT = 100;
 export { LIMIT };
```

```mermaid
flowchart LR
  A[Client] --> B{Online?}
  B -->|yes| C[Send]
  B -->|no| D[Queue]
```

> [!WARNING]
> Old clients still send single writes.

<details>
<summary>Full log</summary>

Two retries, then a clean run.

```
ok 1 - drains
ok 2 - retries
```

</details>

<p>HTML <b>becomes</b> text, and <script>alert(1)</script> never runs.</p>

![A gradient](data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIzMjAiIGhlaWdodD0iMTIwIj48cmVjdCB3aWR0aD0iMzIwIiBoZWlnaHQ9IjEyMCIgZmlsbD0iIzI0NGU3YSIvPjxjaXJjbGUgY3g9IjE2MCIgY3k9IjYwIiByPSI0MCIgZmlsbD0iI2YyYjg0YiIvPjwvc3ZnPg==)

Inline math $e^{i\pi} + 1 = 0$ and a display:

$$
\int_0^1 x^2 \, dx = \frac{1}{3}
$$

[^why]: Two tabs could drain the same queue.
