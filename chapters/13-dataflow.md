# 13. A Philosophy of Streaming Systems

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch13.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After this chapter you should be able to:

- Argue why large applications combine several specialized data systems, and why keeping them consistent through an ordered log of changes (derived data) usually beats distributed transactions; state the limits of total ordering.
- Explain how batch and stream processing combine (reprocessing, backfills, lambda and kappa architectures) to evolve derived data.
- Describe "unbundling the database": composing storage engines via logs, designing applications as dataflow, and moving the boundary between the write path and the read path (including pushing derived state to clients).
- Apply the end-to-end argument: use idempotency keys to suppress duplicates across the whole request path, and enforce constraints (uniqueness, multi-partition transfers) with partitioned logs instead of atomic commit.
- Distinguish timeliness from integrity, and design systems that can be audited ("trust, but verify").

This chapter pulls Chapters 4–12 together into a view of how data systems *should* be built; the examples are original illustrations.

## Integrating data systems
Use one authoritative data path plus explicit, rebuildable projections instead of unverifiable dual writes.

No single tool serves every access pattern: OLTP databases, search indexes, caches, warehouses, vector indexes and feature stores each optimize for different queries. Applications therefore hold the *same* data in several forms, and keeping the copies consistent is the central design problem.

### Combining specialized tools

A warehouse, search engine, and online store can each answer different queries. Identify the source position and transformation version for each result.

**Systems of record vs derived data.** A *system of record* (source of truth) holds the authoritative version of each fact, written once. *Derived data* (caches, indexes, materialized views, aggregates, ML models) is produced from it by a deterministic transformation and could be rebuilt from it if lost. Being explicit about which is which tells you where each fact is authoritative.

**Order changes through one log.** Chapter 12 showed that dual writes cause permanent divergence when two clients race. If instead every change is first appended to one ordered log (the database's replication log via CDC, or an event log via event sourcing) and every derived system applies the log in order, all derived systems converge on states consistent with some prefix of the log. That prefix position (offset) is what each derived result should be labelled with, along with the version of the code that produced it.

**Derived data vs distributed transactions.** Both aim to keep several systems consistent. They make opposite trade-offs:

| | Distributed transactions (2PC/XA, Chapter 8) | Derived data via an ordered log |
|---|---|---|
| Ordering of writes | Locks (two-phase locking) | Order of the log |
| Atomicity | Atomic commit across all systems | Deterministic retry + idempotence: each consumer eventually applies each event exactly once in effect |
| Reads | Linearizable: read your own write everywhere at once | Asynchronous: derived views lag, no read-your-writes by default |
| Failure behaviour | A slow or failed participant blocks everyone (failure amplification; a coordinator crash leaves locks held) | A slow consumer falls behind alone; others proceed |
| Heterogeneous systems | Need every system to support the same protocol (rare) | Any system that can consume a log |

The log approach gives up immediate cross-system consistency in exchange for fault isolation and simpler, more scalable components. Where an application needs read-your-writes on a derived view, it can wait for the view to reach the offset of its own write.

#### The limits of total ordering

A single totally ordered log needs all events to pass through one leader. That breaks down when:

- **Throughput** exceeds what one leader (one partition) can handle. If one partition sustains 50,000 events/s and the system needs 400,000/s, you need at least 400,000 / 50,000 = 8 partitions, and order between partitions is undefined.
- **Geography**: with datacenters on several continents, each usually has its own leader to avoid cross-continent latency on every write (multi-leader, Chapter 6), so there is no single order across regions.
- **Microservices**: each service owns its own database and log, with no shared order between them.
- **Offline-capable clients** (mobile apps, local-first software) accept writes while disconnected, so their order relative to others is decided later.

Building a total order is equivalent to total order broadcast, which is equivalent to consensus (Chapter 10), and consensus algorithms are designed around a single leader's throughput. So in practice systems order events *per key* or *per partition* and handle causality across partitions explicitly. Example of the danger: a user removes a colleague from a shared project and then posts a confidential update. If "removed" and "posted" go to different partitions, a notification service might process the post first and notify the removed colleague. Fixes include routing causally related events by the same key, attaching to each event the ID of the state it was based on (the post records the membership version the author saw), or logical timestamps (Chapter 10).

### Combining bounded and continuous jobs

Replay a bounded prefix to build a result and then continue from its end in a live stream. Use the same transform semantics or compare parity before cutover.

Batch (Chapter 11) and stream processing (Chapter 12) are two ways of running the same kind of derivation function: batch over a bounded snapshot, stream over an unbounded log. Combining them is routine:

- **Backfill, then follow.** Process history as a bounded job up to offset N, then stream from N + 1. This equals one stream job from offset 0 only if both use the same logic and the handoff is exact (no gap, no overlap).
- **Reprocessing for schema evolution.** Build the restructured view alongside the old one from the same log, compare, shift readers gradually (1 %, 10 %, ...), and retire the old view when confident. Every step is reversible, unlike an in-place migration.
- **Lambda architecture** (historical): a batch layer (accurate, slow) and a speed layer (approximate, fast) merged at query time. Drawbacks: logic written twice, complex merging.
- **Kappa architecture / unified engines**: one stream codebase handles live data and reprocessing (replay from an earlier offset). Flink, Spark Structured Streaming and Beam-style APIs supply replay, event-time windows that give identical results in replay, and exactly-once state.

## Unbundling storage

A database provides transactions, indexing, and replication together. Splitting them can improve workload fit but reintroduces contracts the bundled engine handled for you.

Look inside one database. A secondary index is derived data that the database keeps in sync with the primary table automatically. `CREATE INDEX` scans a consistent snapshot of the table, builds the index, then applies all writes that happened during the build and keeps applying new ones: exactly the "snapshot plus change stream" recipe of CDC (Chapter 12). Replication logs, materialized views and triggers are the same idea. The dataflow of an application spanning many systems can be seen as one big database whose internal machinery has been pulled apart ("unbundled") and wired together with logs. This echoes the Unix philosophy from Chapter 11: small tools, a uniform interface (the log), composition.

### Combining storage engines

Derive a search index from the durable order log. Record checkpoints and decide whether search results may lag order creation.

Two ways to make many storage systems behave as one:

- **Federated databases (unifying reads)**: one query interface over many underlying engines (for example a SQL engine that queries Postgres, object storage and a search index in place). Good for querying; it does not help keep the stores consistent with each other.
- **Unbundled databases (unifying writes)**: an ordered log of changes plus consumers that keep each store in sync, the equivalent of the database's own index maintenance, but across system boundaries. This is the harder and more valuable half.

Making unbundling work requires every consumer to be able to apply events in order, idempotently, and to resume from a recorded checkpoint. The log, not the network calls between components, is the integration contract. Loose coupling follows: if the search cluster is down for an hour, orders are still accepted; the indexer catches up from its checkpoint afterwards, and search simply lags in the meantime. Whether that lag is acceptable is a product decision, so state it explicitly and expose it.

When is this worth it? Unbundling is not a goal in itself. If a single database meets all your needs, use it: one engine with one transaction model is simpler. Composition pays off when no single product covers the required range of workloads.

### Building around dataflow

Make changes flow from source through transformations with versioned contracts. Do not use every update trigger as a new independent authority.

**Application code as a derivation function.** Creating a secondary index is a standard derivation; full-text indexing (tokenizing, stemming), ML feature extraction or a cache of rendered pages are custom derivation functions. In a dataflow design, application code is a stream operator that consumes changes and produces derived state, and the infrastructure handles ordering, fault tolerance and state.

**Separation of application code and state.** Most web services are stateless processes that keep state in a database. A dataflow system makes state changes *subscribable*: instead of the application repeatedly asking a database "has this changed?", the change itself flows to whoever depends on it.

**Stream processing vs RPC between services.** Suppose an order service must apply a customer's loyalty-tier discount, owned by a loyalty service.

- *RPC style*: on each order, call the loyalty service synchronously. The order path now depends on the loyalty service's latency and availability, and replaying old orders gives today's tiers, not the tiers at order time.
- *Dataflow style*: the order service subscribes to the stream of tier changes and keeps a local table (a stream–table join, Chapter 12). Processing an order is a local lookup: faster, and still works if the loyalty service is down. If tier changes are versioned, the join can even use the tier valid at the order's event time, making reprocessing deterministic.

The second style replaces a synchronous network request with a local read of precomputed state, at the cost of the local copy lagging.

The opposite failure is a web of triggers and webhooks each writing onward as if it were an authority. Each derived view should have one upstream source and a versioned transformation, so it can be rebuilt.

### Watching computed state

Notify consumers when a derived view advances; expose freshness and result versions so clients can reason about inconsistencies.

**Write path vs read path.** Derived data splits work between writing and reading. A search index works on the write path so queries are cheap; without one, every query scans everything. Caches, materialized views and precomputed timelines shift the boundary toward writes; lazy computation shifts it toward reads (fan-out on write vs on read, Chapter 2).

**Pushing state to clients.** Instead of fetching a snapshot that goes stale, clients can subscribe (server-sent events, WebSockets, local-first sync protocols), extending the write path to the device, whose local store becomes one more derived view.

**Reads as events.** Writing read requests to a stream records what a user saw before acting (useful for auditing decisions) and enables distributed queries over partitioned state, at extra storage and I/O cost.

**Freshness metadata.** Because derived views lag, a view should say how fresh it is: "results as of log offset 18,204, built by indexer v12, 3.1 s behind head". Clients can then reason about inconsistencies (an order not yet visible in search) instead of treating them as bugs, and an application can wait until the view has passed the offset of its own write when it needs read-your-writes.

## Aiming for correct systems

State which invariant lives at which boundary, and test failure histories.

Transactions (Chapter 8) have been the traditional tool for correctness, but they are coarse, they do not span heterogeneous systems, and even serializable transactions do not cover every failure path (a client that retries after a timeout, a bug in application code). This section looks at how to get correctness in dataflow systems.

### End-to-end guarantees

Transport delivery alone cannot prove the customer was charged once. Use an application request identity and transaction boundary where the effect occurs.

**The end-to-end argument** (Saltzer, Reed and Clark, 1984): a function such as duplicate suppression or integrity checking can be implemented completely and correctly only with knowledge held by the endpoints of the communication. Lower layers can help with performance, but cannot provide the guarantee by themselves.

Duplicate suppression at every lower layer still leaves gaps:

- TCP removes duplicate packets *within one connection*. If the connection drops after the server committed a transfer but before the client received "OK", the client retries on a new connection, and TCP cannot tell that the new request duplicates the old one.
- A database transaction is atomic, but if the client does not know whether the commit happened, a retry runs a second transaction.
- The user's browser may resubmit a form, and a load balancer may retry a request to another backend.

The fix is an **idempotency key** (request ID) generated at the true endpoint, the client, *before* the first attempt, and carried through every hop. The server records it *in the same transaction* as the effect, under a uniqueness constraint, so the effect and the record of "this request was handled" commit or fail together. A duplicate then violates the constraint and is ignored, or answered with the stored original response. The `requests` table also serves as an event log of what was requested.

#### Worked example 1: an idempotent transfer

```python
import sqlite3, uuid

db = sqlite3.connect(":memory:")
db.executescript("""
CREATE TABLE accounts(id TEXT PRIMARY KEY, balance INT);
CREATE TABLE requests(request_id TEXT PRIMARY KEY, src TEXT, dst TEXT, amount INT);
INSERT INTO accounts VALUES ('alice', 100), ('bob', 0);
""")

def transfer(request_id, src, dst, amount):
    """Server side: the request id and the effect commit in ONE transaction."""
    try:
        with db:
            db.execute("INSERT INTO requests VALUES (?, ?, ?, ?)",
                       (request_id, src, dst, amount))       # fails on a duplicate id
            db.execute("UPDATE accounts SET balance = balance - ? WHERE id = ?", (amount, src))
            db.execute("UPDATE accounts SET balance = balance + ? WHERE id = ?", (amount, dst))
        return "applied"
    except sqlite3.IntegrityError:
        return "duplicate ignored"

rid = str(uuid.uuid4())              # generated ONCE by the client, before the first try
print(transfer(rid, "alice", "bob", 30))   # response lost in transit: client times out...
print(transfer(rid, "alice", "bob", 30))   # ...and retries with the SAME id
print(transfer(str(uuid.uuid4()), "alice", "bob", 30))   # a genuinely new transfer
print(dict(db.execute("SELECT * FROM accounts")))
```

Output:

```text
applied
duplicate ignored
applied
{'alice': 40, 'bob': 60}
```

Check: two distinct transfers of 30 leave alice with 100 − 60 = 40 and bob with 60; the retry had no effect. Two details matter. If the client generated a new ID on each retry, the server could not recognize the duplicate. And if the server recorded the ID in a *separate* step after the transfer, a crash between the two would let a retry apply the transfer twice. The key's protection depends on it committing atomically with the effect.

### Enforcing constraints

Uniqueness needs coordination over the value's authority; partitioning by that value can make enforcement local to one owning partition.

**Uniqueness requires consensus** among everyone who might claim the same value: two concurrent requests for username "maria" must agree on a single winner. The usual way is to funnel all requests for a value through a single leader. A log makes that leader explicit and scalable:

1. Every claim for a name is appended to a log partition chosen by hashing the name, so all claims for the same name land in the same partition, in a definite order.
2. One stream processor per partition reads claims sequentially and keeps a local table of taken names. For each claim, it accepts if the name is free (and records the owner), otherwise rejects.
3. The client waits for the decision on an output stream (it is asynchronous but deterministic).

Throughput scales with the number of partitions, because different names do not interact.

#### Worked example 2: uniqueness by partitioned log

```python
import zlib

P = 4
part = lambda name: zlib.crc32(name.encode()) % P

claims = [("r1", "u17", "maria"), ("r2", "u42", "maria"), ("r3", "u42", "maria_2"),
          ("r4", "u99", "li"), ("r5", "u17", "li")]          # in log append order
logs = {p: [] for p in range(P)}
for req in claims:
    logs[part(req[2])].append(req)       # all claims for one name share a partition

taken, decisions = {}, {}
for p in range(P):                       # each partition: one sequential processor
    for rid, user, name in logs[p]:
        if name in taken:
            decisions[rid] = f"rejected ({name} owned by {taken[name]})"
        else:
            taken[name] = user
            decisions[rid] = "accepted"
for rid, _, name in claims:
    print(rid, name, "partition", part(name), "->", decisions[rid])
```

Output:

```text
r1 maria partition 1 -> accepted
r2 maria partition 1 -> rejected (maria owned by u17)
r3 maria_2 partition 2 -> accepted
r4 li partition 0 -> accepted
r5 li partition 0 -> rejected (li owned by u99)
```

The partitions can be processed in any order or in parallel; only the order *within* a partition decides conflicts. Replaying the log reproduces the same decisions, which makes the processor easy to recover.

**Multi-partition requests without atomic commit.** A transfer between accounts in different partitions touches three things: the request, the source account and the destination account. Instead of a distributed transaction:

1. Append the transfer request, with its unique request ID, to a request log partition (a single atomic append).
2. A processor reads the request log and *deterministically* derives a debit event for the source partition and a credit event for the destination partition, each tagged with the request ID. (A real system would first check the balance, which it can do by routing the request to the source account's partition and emitting the credit only if the debit succeeds.)
3. Each account partition applies events idempotently, deduplicating by request ID.

If the processor crashes, it resumes from its request-log checkpoint and re-emits the same events; idempotence makes the duplicates harmless.

#### Worked example 3: crash in the middle of a derived transfer

```python
requests = [("t1", "alice", "bob", 30), ("t2", "bob", "carol", 10)]

def derive(req):
    rid, src, dst, amt = req
    return [(src, rid, -amt), (dst, rid, +amt)]

balances = {"alice": 100, "bob": 0, "carol": 0}
applied = {a: set() for a in balances}         # per-account record of applied requests

def apply(event):
    acct, rid, delta = event
    if rid in applied[acct]:
        return False                           # replayed after a crash: no effect
    applied[acct].add(rid)
    balances[acct] += delta
    return True

outbox = [e for r in requests for e in derive(r)]
for e in outbox[:3]:                           # processor crashes after 3 of 4 events...
    apply(e)
print("after crash:", balances, "sum =", sum(balances.values()))
for e in outbox:                               # ...restarts from the request log
    apply(e)
print("after replay:", balances, "sum =", sum(balances.values()))
```

Output:

```text
after crash: {'alice': 70, 'bob': 20, 'carol': 0} sum = 90
after replay: {'alice': 70, 'bob': 20, 'carol': 10} sum = 100
```

Interpretation: after the crash, bob has been debited for t2 but carol not yet credited, so 10 units are "in flight" and the total reads 90. That is a temporary **timeliness** problem, not data loss: the request log still holds t2, and replay completes it. After replay, the total is back to 100 and nobody was debited twice, because each account skipped request IDs it had already applied. Integrity held throughout, since every effect is traceable to exactly one request.

### Freshness and integrity

A view can be stale and internally correct for a known offset, or fresh and incorrect because a write was lost. Monitor both.

"Consistency" mixes two different requirements:

- **Timeliness**: users observe the system in an up-to-date state. A violation is temporary (a stale read from a lagging replica or derived view) and is cured by waiting. This is "eventual consistency".
- **Integrity**: absence of corruption, meaning no lost data, no contradictory or false records, derived data that matches its source. A violation is permanent ("perpetual inconsistency"), and waiting does not fix it; it needs explicit repair.

Integrity usually matters much more: a credit card statement that omits a transaction made in the last day is fine (timeliness), but a statement whose total does not equal the sum of its transactions is not (integrity).

ACID transactions give both at once. Log-based dataflow systems decouple them: they give up timeliness (asynchronous derivation) but can preserve integrity through deterministic derivation, idempotence and end-to-end request IDs, as worked example 3 shows.

**Loosely interpreted constraints.** Many business "constraints" are already handled with apologies rather than prevention: airlines overbook and compensate, shops oversell and backorder, a bank may let an account go overdrawn and charge a fee. If the cost of an occasional violation plus a compensating action is acceptable, the constraint can be checked *after* the fact, asynchronously, and the write path avoids synchronous coordination. Only constraints whose violation is unacceptable (do not hand out the same seat twice to people already sitting in it) need coordination up front. This leads to **coordination-avoiding** designs: integrity everywhere, synchronous coordination only where strictly necessary, and better performance and availability (including during network partitions and across regions) as a result.

### Verification

Periodically recompute aggregates from authoritative data and compare hashes or counts at equivalent positions. Verify a gap before repairing; comparisons at different positions can legitimately differ.

**Trust, but verify.** System models (Chapter 9) assume some things never happen: data on disk is not corrupted, CPUs compute correctly, the database has no bugs. In reality disks flip bits, memory errors occur, and databases have had serious isolation bugs found by testing tools such as Jepsen; application bugs and bad deployments are far more common still. Auditing means checking integrity continually instead of assuming it:

- **Recompute and compare** a view, aggregate, checksum or count from the system of record with the live view *at the same log position*: a mismatch there means loss or corruption; at different positions it may be lag.
- **Design for auditability**: an event log records what happened and deterministic derivation can be rerun and checked; in-place updates hide history.
- **Check end to end**: per-component checks miss corruption between components.
- **Cryptographic tools** (hash chains, Merkle trees, as in certificate transparency logs) make tampering with an append-only log evident.
- **Repair carefully**: locate the first bad offset (binary search on prefix checksums), then rebuild from the log rather than patching by hand.

#### Worked example 4: stale vs broken views

```python
import hashlib, json

log = [("ann", 5), ("bob", 3), ("ann", -2), ("cat", 7), ("bob", 4), ("ann", 1)]

def build(events):
    view = {}
    for k, d in events:
        view[k] = view.get(k, 0) + d
    return view

def digest(view):
    return hashlib.sha256(json.dumps(view, sort_keys=True).encode()).hexdigest()[:12]

stale  = build(log[:4])                       # consumer is behind: offset 4 of 6
broken = build(log[:2] + log[3:])             # consumer silently lost offset 2
for name, view, upto in [("stale", stale, 4), ("broken", broken, 6)]:
    ok = digest(view) == digest(build(log[:upto]))   # compare at the SAME position
    print(f"{name:6} view={view} claims offset {upto}: {'OK' if ok else 'MISMATCH'}")
```

Output:

```text
stale  view={'ann': 3, 'bob': 3, 'cat': 7} claims offset 4: OK
broken view={'ann': 6, 'bob': 7, 'cat': 7} claims offset 6: MISMATCH
```

Check: up to offset 4 the true state is ann 5 − 2 = 3, bob 3, cat 7, so the stale view is correct *for its offset* (timeliness issue only). The broken view claims to include all 6 events, but ann should be 5 − 2 + 1 = 4, not 6: the −2 at offset 2 was lost, an integrity violation that waiting will never fix. Comparing the stale view with the full log's state would also differ, so the comparison is meaningful only at equal positions.

## Common mistakes and exam traps

- **"Eventual consistency means anything goes."** Integrity must still hold; only timeliness is relaxed.
- **Thinking TCP, at-least-once brokers or database transactions alone prevent duplicate effects.** Only an end-to-end request ID, stored atomically with the effect, does.
- **Generating the idempotency key on the server, or anew per retry.** It must come from the client, once per logical request.
- **Assuming a global total order is free.** It requires a single leader (consensus) and limits throughput; partitioned systems order per key only.
- **Equating lambda and kappa architectures**: lambda runs two code paths (batch + speed); kappa uses one stream codebase and replays.
- **Calling unbundling a goal.** It is a response to workload diversity; one database is simpler when it suffices.
- **Federation vs unbundling**: federation unifies reads (queries); unbundling unifies writes (change propagation).
- **Comparing derived views at different offsets** and "repairing" a difference that is only lag.
- **Treating every constraint as needing synchronous coordination**, when compensation (apology) may be acceptable.

## Takeaway

Derive redundant views from an authority and verify end-to-end effects at their true boundaries.

Cheat sheet:

| Idea | One-line summary |
|---|---|
| System of record vs derived | One authoritative copy; everything else is rebuildable by deterministic transformation |
| Ordered log | Single order of changes ⇒ derived systems converge; label results with offset and code version |
| Log vs 2PC | Log: async, fault-isolating, idempotent; 2PC: synchronous, linearizable, failure-amplifying |
| Total order limits | One leader's throughput; multi-region; microservices; offline clients ⇒ order per key + explicit causality |
| Batch + stream | Backfill to offset N then stream from N + 1; reprocess for schema changes; lambda (two paths) vs kappa (one) |
| Unbundling | DB internals (indexes, replication, views) rebuilt across systems with logs; federation = unified reads |
| Dataflow apps | Code = derivation function; subscribe to changes instead of RPC; local state from streams |
| Write/read path | Precomputation shifts work to the write path; push updates to clients; expose freshness |
| End-to-end argument | Correctness needs endpoint knowledge: client-generated idempotency key, committed with the effect |
| Constraints | Uniqueness: partition by value, process sequentially. Multi-partition: request log + derived idempotent events |
| Timeliness vs integrity | Staleness heals with time; corruption does not. Integrity is the one to protect |
| Verification | Recompute from source at the same offset, hash chains / Merkle trees, end-to-end checks |

## Check yourself

Can two derived stores both be correct at different offsets? Answer: yes; report version and freshness so consumers know what comparisons mean.

#### Practice problems

**1. Log vs 2PC.** An order service must update its database, a search index and a warehouse. Give three concrete differences between using XA two-phase commit and using CDC into a log consumed by the index and warehouse.

**Solution.** (1) Failures: under 2PC a slow or crashed search cluster blocks order commits (in-doubt transactions hold locks); with a log, orders commit and the indexer catches up from its checkpoint. (2) Reads: 2PC makes the order visible everywhere at commit; with a log, search may miss a new order for seconds. (3) Participants: 2PC needs one shared protocol everywhere; a log needs only ordered, idempotent consumers, and new consumers can be added by replaying.

**2. Where does the key live?** A payment client times out and retries. For each design, say whether duplicates are prevented: (a) the server generates a request ID on receipt; (b) the client generates an ID per attempt; (c) the client generates one ID per logical payment, and the server inserts it into a uniqueness-constrained table in a separate transaction *after* charging; (d) as (c) but in the same transaction as the charge.

**Solution.** (a) No: each retry gets a new server-side ID. (b) No: same problem, created on the client. (c) No: a crash after the charge but before the insert leaves no record, so the retry charges again (and if the order were reversed, a crash would record a payment that never happened). (d) Yes: the charge and the record commit atomically, and a retry hits the uniqueness constraint. This is the end-to-end argument: only the endpoint knows two attempts are one request.

**3. Uniqueness by log order.** Claims for username "zed" are appended to its partition in the order r7 (wall clock 10:00:05), r3 (10:00:02), r9 (10:00:07). Which claim wins, and why is it acceptable that it is not the one with the earliest timestamp?

**Solution.** r7 wins: it is first in log order, and the processor decides by log order, so r3 and r9 are rejected. Wall clocks on different clients are not synchronized (Chapter 9), so "earliest timestamp" is not a trustworthy notion of first anyway. What matters for correctness is that every replica and every replay agrees on one winner, which a single ordered partition guarantees.

**4. Timeliness or integrity?** Classify: (a) the search index shows a product 4 s after it is created; (b) a crash lost one credit event, so a balance is permanently 10 too low; (c) a dashboard shows yesterday's revenue until the nightly job finishes; (d) a cache still serves a deleted item a week later because an invalidation message was dropped.

**Solution.** (a) Timeliness: it heals by itself. (b) Integrity: it never heals without repair. (c) Timeliness: the view is correct for its stated date. (d) Integrity: the cache disagrees with its source indefinitely. (d) shows how a "freshness" mechanism (invalidation) failing becomes an integrity bug; the cure is to derive the cache from the change log with checkpoints, or to give cache entries a TTL so the divergence is bounded.

**5. Total order limits.** One log partition sustains 50,000 events/s; the system needs 400,000 events/s. What is the minimum number of partitions, and what ordering guarantee remains? A user removes Bob from a project and then posts a confidential update. How do you prevent Bob being notified of the post?

**Solution.** At least 400,000 / 50,000 = 8 partitions. Order is guaranteed only within a partition (per key), not across. To keep the removal and the post causally ordered: partition both by project ID so they are in the same partition; or include in the post event the membership version it was based on, so the notifier waits until it has applied that version before computing recipients; or attach logical timestamps (Chapter 10) and process in causal order.

**6. Backfill handoff.** A new materialized view is built by a batch job over the event log up to offset 9,999,999, and then a streaming job is started. From which offset must the streaming job start, and what goes wrong if it starts at 9,999,000 or at 10,000,500?

**Solution.** It must start at 10,000,000, immediately after the last offset the batch job included. Starting at 9,999,000 replays 1,000 events already included, double-counting them unless every update is idempotent (for example "set" rather than "add", or deduplication by offset). Starting at 10,000,500 skips 500 events entirely: a permanent integrity hole. Record the exact handoff offset with the batch output.

**7. Locating corruption.** A derived balance table disagrees with a rebuild from a log of 10⁶ events. You can compute the checksum of the derived state after any prefix of the log, both from the rebuild and from the live system's per-offset snapshots. How many comparisons does it take to find the first bad offset?

**Solution.** Binary search on the prefix length: if checksums agree up to offset m, the first divergence is later; otherwise it is at or before m. Each comparison halves the range, so ⌈log₂ 10⁶⌉ = 20 comparisons suffice. Then inspect the event at that offset (lost, duplicated or misapplied), fix the cause, and rebuild the view from the log rather than patching values.

**8. Apology vs prevention.** A ticket shop with three regional datacenters sells seats for a general-admission event with 10,000 places. Propose a design that avoids cross-region coordination on every sale, and say when it would be unacceptable.

**Solution.** Give each region a quota (escrow), say 3,334 + 3,333 + 3,333 = 10,000, and let each region sell from its own quota with only local coordination. A background process rebalances unused quota between regions asynchronously. If a region runs out, it requests more quota or puts buyers on a waitlist. A small risk of overselling (from bugs or emergency quota moves) can be handled by compensation such as refunds and vouchers. This is unacceptable for *assigned* seats, where two people holding the same seat is not compensable on the night: that constraint needs per-seat coordination (route each seat to one partition or leader).

## Paired lab

Materialize an idempotent latest-version projection from replay. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/13-dataflow.py)
- [Rust source](../examples/rust/13-dataflow.rs)
