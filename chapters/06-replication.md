# 6. Replication

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch06.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After working through this note you should be able to:

- Describe single-leader, multi-leader and leaderless replication, and give the main use cases and failure modes of each.
- Compare synchronous, semi-synchronous and asynchronous replication; explain how a new follower is set up, how a follower catches up, and what can go wrong in leader failover (lost writes, split brain, bad timeouts).
- Compare statement-based, write-ahead-log shipping and logical (row-based) replication logs, and explain change data capture.
- Recognise the three replication-lag anomalies (read-your-writes, monotonic reads, consistent prefix reads) in a scenario and propose a fix for each.
- Resolve write conflicts with last-write-wins, merging, CRDTs or operational transformation, and compare version vectors to decide "happened before" versus "concurrent".
- Do quorum arithmetic (w + r > n, failures tolerated, stale-read probability), explain sloppy quorums, hinted handoff, read repair and anti-entropy, and run the version-number algorithm for detecting concurrent writes by hand.

## One leader
A single leader orders writes; followers apply a log. This simplifies conflicts, but failover must prevent two authorities.

**Replication** means keeping a copy of the same data on several machines (**replicas**) connected by a network. Reasons:

- **Availability / fault tolerance**: keep working when some machines fail.
- **Latency**: keep data geographically close to users.
- **Read throughput**: spread read queries over many machines.

If the data never changed, replication would be trivial (copy once). All the difficulty is in **handling changes**. This chapter assumes each replica holds the whole dataset; splitting a large dataset into shards is [chapter 7](07-sharding.md), and the two are usually combined.

**Leader-based (single-leader, primary-backup, active/passive) replication:**

1. One replica is the **leader** (primary). All writes go to it; it writes them to its local storage.
2. The leader sends each change to the other replicas, the **followers** (secondaries, read replicas), as a **replication log** or change stream.
3. Each follower applies the changes **in the same order** as the leader.
4. Reads may go to the leader or to any follower; writes only to the leader.

Used by PostgreSQL, MySQL, Oracle Data Guard, SQL Server availability groups, MongoDB, and log-based brokers like Kafka; consensus systems such as Raft also elect a single leader. Because one node orders all writes, there are no write conflicts between replicas.

### Synchronous or asynchronous

- **Synchronous** follower: the leader waits until the follower confirms it has the write before reporting success to the client. Guarantee: the follower has an up-to-date copy, so the acknowledged write survives a leader failure. Cost: if the synchronous follower is slow or unreachable, **writes block**.
- **Asynchronous** follower: the leader sends the change but does not wait. Writes are fast and continue even if all followers lag, but if the leader fails, writes it acknowledged that have not reached any follower are **lost**: acknowledged writes are not durable.
- **Semi-synchronous**: in practice, making *all* followers synchronous is impractical (any one outage halts writes). Usually **one** follower is synchronous and the rest asynchronous; if the synchronous one becomes slow, an asynchronous one is promoted to synchronous. This guarantees the data is on at least two nodes.

Fully asynchronous replication is common, especially with many followers or geographically distributed ones, accepting the durability trade-off. (Chain replication, used in some systems, is a variant that achieves strong guarantees with good throughput; consensus-based replication, [chapter 10](10-consensus.md), waits for a majority.)

Latency illustration: the leader's own commit takes 2 ms; follower F1 in the same region acknowledges after 3 ms more, F2 in another region after 80 ms. Asynchronous: client sees about 2 ms. Semi-synchronous with F1: about 5 ms. Synchronous with both: about 82 ms, and any F2 outage stops writes.

### Bootstrapping replicas

Adding a new follower (to increase replicas or replace a failed node) cannot be done by simply copying data files while writes continue: different parts of the copy would reflect different moments. Locking the database for the copy would stop writes. The standard procedure:

1. Take a **consistent snapshot** of the leader's database at some point in time, ideally without taking locks (most databases can, e.g. for backups).
2. Record the snapshot's **exact position in the replication log** (PostgreSQL's log sequence number, MySQL's binlog coordinates or GTID set).
3. Copy the snapshot to the new follower.
4. The follower connects to the leader and requests **all changes since that position**.
5. When it has processed the backlog it has **caught up** and continues to stream changes as they happen.

Without step 2 the follower cannot know where to start: starting too early double-applies changes (wrong for non-idempotent operations like `count = count + 1`); starting too late silently loses changes.

### Node failure

**Follower failure: catch-up recovery.** Each follower keeps on its local disk a log of the changes it has received and the position up to which it has applied them. After a crash or network interruption it reconnects and requests all changes after that position. This is simple because the follower's state is defined by a log position.

**Leader failure: failover.** One follower must be promoted, clients must send writes to it, and other followers must follow it. Failover can be manual or automatic:

1. **Detect** that the leader has failed. There is no foolproof method: nodes ping each other and a node that does not respond for some **timeout** (say 30 s) is assumed dead.
2. **Choose a new leader**, by election among the remaining replicas or by a previously chosen controller node. The best candidate is usually the replica with the **most up-to-date** data (to minimise loss). Getting all nodes to agree is a consensus problem ([chapter 10](10-consensus.md)).
3. **Reconfigure**: clients send writes to the new leader; if the old leader comes back, it must recognise that it is no longer the leader and become a follower.

What goes wrong:

- **Lost writes with asynchronous replication.** The new leader may not have received the last writes of the old one. If the old leader rejoins, its unreplicated writes conflict with new ones; the usual fix is to **discard** them, which violates clients' durability expectations.
- **Discarded writes are dangerous when other systems saw them.** In a widely reported incident of this type, a promoted MySQL follower lagged the old leader and reissued autoincrement primary keys that the old leader had already assigned; those keys were also used in a Redis cache, so some records became associated with the wrong user and private data was shown to other users.
- **Split brain**: two nodes both believe they are leader and both accept writes, with no process for resolving conflicts, leading to lost or corrupted data. Safety mechanisms try to shut one down (**fencing**, or "STONITH: shoot the other node in the head"), but a poorly designed mechanism can shut down both.
- **Choosing the timeout**: too long means a longer outage before recovery; too short means unnecessary failovers when a node is merely slow (load spike, network glitch, garbage-collection pause), and an unnecessary failover under high load makes the overload worse.

A robust design uses **terms (epochs)** that increase with each election, and **fencing tokens**: storage and clients reject requests carrying an older term, so a deposed leader cannot do damage even if it still thinks it leads ([chapter 9](09-failures.md)). Many operations teams prefer manual failover for these reasons.

#### Worked example 1: what an asynchronous failover loses

The leader has acknowledged writes up to log position (LSN) 1050. Follower F1 has applied up to 1042, F2 up to 1047. The leader crashes.

1. Promote the most up-to-date follower, F2. Writes 1048, 1049, 1050 (3 writes) were acknowledged to clients but exist nowhere else: they are lost. Promoting F1 would lose 1043–1050, 8 writes.
2. F1 must now catch up from F2: it requests entries after 1042, receiving 1043–1047 from F2's log.
3. If the table uses an autoincrement key and the old leader had assigned IDs 1001–1003 in the lost writes, F2's counter is behind and it will assign 1001–1003 again to *different* rows. Any external system that saw the old IDs (cache, search index, emails sent to customers) now refers to the wrong rows. Mitigations: semi-synchronous replication, keys not generated by a counter on the leader (e.g. UUIDs), or never exposing writes externally before they are replicated.

### Replication log styles

**Statement-based replication.** The leader logs every write statement (`INSERT`, `UPDATE`, `DELETE`) and followers execute them. Compact, but breaks whenever a statement is **nondeterministic** or depends on existing state:

- functions like `NOW()` or `RAND()` give different results on each replica;
- autoincrement columns, or `UPDATE ... WHERE <condition>` statements, depend on existing data and must run in exactly the same order (limiting concurrent transactions);
- triggers, stored procedures and user-defined functions may have side effects.

Workarounds exist (the leader replaces `NOW()` with a constant before logging), but there are many edge cases. MySQL used statement-based replication by default in older versions and now defaults to row-based logging; VoltDB uses statement-style replication and requires deterministic transactions.

**Write-ahead log (WAL) shipping.** The storage engine already writes an append-only log of every byte-level change (the WAL of a B-tree, or the log segments of an LSM engine; see [chapter 4](04-storage.md)). Send the same log to followers, which rebuild identical data structures. Used by PostgreSQL (physical streaming replication) and Oracle. Disadvantage: the log describes data at a very low level (which bytes changed in which disk block), so replication is **coupled to the storage engine and its version**. If leader and followers must run the same version, you cannot do a zero-downtime upgrade by upgrading followers first and then failing over.

**Logical (row-based) log replication.** Use a separate log format for replication, decoupled from storage internals. A logical log for a relational database is a sequence of records at row granularity:

- insert: the new values of all columns;
- delete: enough to identify the row (primary key, or all column values if there is none);
- update: the row identifier and the new values of (at least) the changed columns;
- a transaction touching several rows produces several records followed by a commit record.

MySQL's row-based binlog and PostgreSQL's logical decoding work this way. Benefits: leader and followers can run different versions or even different storage engines, and the log is easy for **external applications** to parse.

**Change data capture (CDC).** Exposing the logical log to other systems (data warehouse, search index, cache, event stream) is change data capture; tools such as Debezium read the database's logical log and publish it to a message broker. This is how derived data systems stay in sync with a database ([chapter 12](12-streams.md)). An older, more flexible but slower alternative is **trigger-based replication**: database triggers write changes to a separate table that an external process reads.

### Observing lag

With asynchronous followers, a read from a follower may see outdated data. If you stop writing and wait, followers eventually catch up: **eventual consistency**. "Eventually" has no bound; normally lag is a fraction of a second, but under load, network problems or a slow follower, it can be seconds, minutes or hours. Monitoring must measure lag directly (leader position minus follower position, or the age of the last applied change); a follower that responds to health checks may still be hours behind.

Three anomalies to know by name:

| Anomaly | What the user sees | Guarantee that prevents it |
|---|---|---|
| Reading your own writes | submits a comment, reloads, the comment is missing (read hit a lagging follower) | **read-after-write (read-your-writes) consistency**: a user always sees their own submitted updates (no promise about other users' updates) |
| Moving backward in time | refreshes twice: first read from an up-to-date follower shows a new comment, second read from a lagging follower does not | **monotonic reads**: after seeing data at some point, a user never sees an older state (weaker than strong consistency, stronger than eventual) |
| Violation of causality | sees an answer before the question it responds to, because they live on different shards replicated with different lag | **consistent prefix reads**: if writes happen in an order, anyone reading sees them in that order |

### Limiting stale observations

**Read-your-writes techniques:**

- Read data the user may have modified **from the leader**; read everything else from followers. Example: a user's own profile is read from the leader; other people's profiles from followers. Only works if most data is not editable by most users.
- Track the time of the user's last update and read from the leader for some window after it (e.g. 1 minute), or avoid followers whose measured lag exceeds that window.
- The client remembers the **position (LSN/timestamp) of its most recent write**; a replica serves the read only once it has applied at least that position (otherwise wait, or route to another replica or the leader).
- Complications: across several devices the "last write position" must be stored centrally rather than on one device; replicas in several datacenters may route the same user's requests to different regions.

**Monotonic reads technique:** make each user always read from the **same replica** (e.g. choose replica = hash(user ID) mod number of replicas). If that replica fails, the user must be rerouted, and the guarantee holds only if the new replica is at least as up to date (or the client tracks the last position it has seen and waits).

**Consistent prefix technique:** write causally related data to the same shard (one ordered log), or track causal dependencies explicitly. Within one single-leader database, followers apply the log in order, so the problem arises mainly with sharded or multi-leader systems.

If the application needs stronger guarantees than this, it is usually simpler to rely on database **transactions** or **linearizable** reads ([chapters 8](08-transactions.md) and [10](10-consensus.md)) than to work around lag in application code.

#### Worked example 2: routing reads by log position

The leader is at LSN 5030. Follower F1 has applied up to 5019, F2 up to 5023, F3 up to 5030.

1. Alice writes a comment; the leader assigns LSN 5021 and returns it to her client, which stores `min_lsn = 5021`.
2. Her next read is routed to F1 (5019 < 5021): F1 must wait until it applies 5021 or redirect the read. F2 (5023 ≥ 5021) and F3 can serve it immediately and include her comment.
3. Bob has not written anything, so any follower can serve his reads, but if he saw data from F3 (position 5030) and then reads from F1 (5019) he moves backward in time. Pinning Bob to one replica, or having his client remember `min_lsn = 5030` from the response, gives monotonic reads.

## More than one leader

Accept writes independently at multiple replicas only with a policy for concurrent changes.

**Multi-leader (active/active, bidirectional) replication** allows more than one node to accept writes; each leader is also a follower of the others. It rarely makes sense within one datacenter (the complexity outweighs the benefit), but it fits three situations: multiple regions, offline-capable clients, and real-time collaboration.

**Replication topologies** among more than two leaders: **circular** (each forwards to the next), **star** (one root forwards to all), **all-to-all** (everyone sends to everyone). In circular and star topologies a write passes through several nodes, so each write is tagged with the IDs of nodes it has visited to prevent infinite loops, and one failed node can interrupt the flow. All-to-all is more fault-tolerant, but some links are faster than others, so messages can **overtake** each other: a follower may receive "update row 7" before "insert row 7". Timestamps do not fix this ordering problem reliably; version vectors (below) do.

### Multiple regions

One leader per region (datacenter); within a region, ordinary leader-follower replication; between regions, each leader replicates asynchronously to the others.

| | Single leader | Multi-leader across regions |
|---|---|---|
| Write latency | every write crosses to the leader's region | writes processed in the local region; replication hidden from the user |
| Region outage | fail over to a follower in another region | each region keeps operating; catches up when the failed region returns |
| Network problems between regions | writes from other regions fail or slow down | tolerated: asynchronous inter-region replication |
| Cost | simple, no write conflicts | **write conflicts**, plus trouble with autoincrement keys, triggers and integrity constraints |

The big downside: the same data can be changed concurrently in two regions. For invariants such as "a seat or a stock item may be sold only once", keep a single authority for that data (or a safe allocation protocol, e.g. pre-assign each region its own share of the stock), because two regions can each accept the last unit.

### Offline and local-first

An application that must work while disconnected (calendar on a phone, notes app) has a local database on each device that acts as a **leader**; changes sync asynchronously with a server and other devices when online. Each device is effectively a "datacenter" with an extremely unreliable network: replication lag can be hours or days. **Local-first software** takes this further: the user's data lives primarily on their device, sync is a background activity, and collaboration works peer to peer or through a server that does not need to be authoritative.

**Real-time collaborative editing** (Google Docs-style) is the same problem with very short lag: each user's local copy accepts edits immediately and changes are exchanged asynchronously. (Making edits wait for a lock on the document would be single-leader replication with transactions, and slow.)

Design requirements: stable operation IDs so retried syncs do not duplicate edits; an explicit policy for conflicts; and a policy for deletion (a delete must be recorded as a tombstone, or a device that missed it will re-sync the old item and resurrect it).

### Conflicting modifications

A **write conflict**: two leaders accept changes to the same record concurrently, e.g. user 1 sets a page title to B and user 2 sets it to C. Each write succeeds locally; the conflict is detected only later, asynchronously.

**Conflict avoidance.** The simplest strategy: make all writes for a given record go through the same leader (e.g. route each user to their "home" region). It breaks down when the designated leader must change (region failure, user moves).

**Convergence.** All replicas must end up in the same final state. Approaches:

- **Last write wins (LWW)**: give each write a timestamp (or unique ID) and keep the one with the highest. Converges, but **silently discards** the other concurrent writes, and with physical clocks a write that happened later in real time can lose to one from a node with a fast clock.
- **Replica priority**: writes from the higher-numbered replica win. Also loses data.
- **Merge the values**, e.g. concatenate (title "B/C") or take the union of sets.
- **Record the conflict** (keep all versions, "siblings") and let application code or the user resolve it: on write (a conflict handler runs in the background as soon as a conflict is detected) or on read (all versions are returned and the application merges them, then writes back the result).

Merging per field is only safe if the fields are truly independent with respect to the application's invariants (merging "end date" from one edit and "start date" from another can produce an invalid interval).

**Automatic conflict resolution:**

- **CRDTs (conflict-free replicated data types)**: data types (counters, sets, maps, ordered lists, text) designed so that concurrent updates on different replicas can always be **merged deterministically**, with all replicas converging to the same state regardless of the order in which updates arrive. State-based CRDTs need a merge function that is commutative, associative and idempotent. Examples: a **G-counter** (grow-only counter) keeps one count per replica, merges by element-wise maximum, and its value is the sum; a **PN-counter** pairs two G-counters for increments and decrements; an **OR-set** (observed-remove set) tags each added element so that a remove only cancels the adds it has seen. Libraries such as Automerge and Yjs implement CRDTs for JSON-like documents and text.
- **Operational transformation (OT)**: used by Google Docs and similar editors. Edits are operations like "insert character at index i"; when two concurrent operations are exchanged, each is **transformed** against the other so that indexes still refer to the intended position.

#### Worked example 3: CRDT counter merge and an OT transform

*G-counter.* Replica A's state is {A: 5, B: 2}; replica B's state is {A: 3, B: 4, C: 1}. Merge = element-wise max = {A: 5, B: 4, C: 1}; value = 5 + 4 + 1 = 10. Merging again with A's state changes nothing (idempotent) and merge(A, B) = merge(B, A) (commutative), so repeated or reordered syncs are harmless. A naive merge that adds the two totals (7 + 8 = 15) double-counts increments both replicas already know about. A PN-counter with increments P = {A: 7, B: 3} and decrements N = {A: 2, B: 1} has value 10 − 3 = 7. (Checked in Python.)

*OT.* The document is "cat". User 1 inserts "s" at index 3 (→ "cats"); concurrently user 2 deletes the character at index 0 (→ "at").

```text
At user 1: apply own insert → "cats"; receive delete(0); 0 < 3 so no change needed → "ats"
At user 2: apply own delete → "at"; receive insert(3, "s"); a deletion happened before
           index 3, so transform the insert to index 2 → insert(2, "s") → "ats"
Both converge to "ats". Without transformation, user 2 would insert at index 3 of "at",
which is past the end of the string.
```

Rule of thumb: CRDTs attach stable unique identifiers to elements so operations commute without transformation; OT keeps plain indexes and transforms them, usually relying on a central server to order operations.

## No designated leader

Clients or coordinators contact multiple replicas, reconcile versions, and repair gaps.

**Leaderless replication** (popularised by Amazon's Dynamo; used in Riak, Cassandra, ScyllaDB and Voldemort, so often called "Dynamo-style") lets **any replica accept writes**. The client sends each write to several replicas in parallel (directly, or through a **coordinator** node that does not impose an ordering), and reads from several replicas in parallel. Version numbers on the values tell the reader which is newest.

### Writes with unavailable replicas

With n replicas, one of which is down, a client sends the write to all n and treats it as successful once w replicas acknowledge. The unavailable replica misses the write. To catch up later:

- **Read repair**: when a client reads from several replicas and notices one returned a stale value, it writes the newer value back to that replica. Works well for frequently read values; rarely read values may stay stale for a long time.
- **Anti-entropy**: a background process compares replicas and copies missing data. It does not copy writes in any particular order, and there may be a significant delay. Comparison is made efficient with **Merkle trees** (hash trees over key ranges: if the root hashes match, the ranges are identical; otherwise descend only into subtrees whose hashes differ).
- **Hinted handoff**: see sloppy quorums below.

#### Quorums for reading and writing

Each value is stored on n replicas; every write must be confirmed by w nodes, every read must query at least r nodes. If

```text
w + r > n
```

then the set of nodes written and the set of nodes read must **overlap** in at least one node (pigeonhole: if they were disjoint they would need w + r ≤ n distinct nodes). So at least one of the r responses is up to date, and the reader picks the value with the newest version. Reads and writes obeying this are called **quorum reads and writes**. Typical choice: n odd (3 or 5) and w = r = ⌈(n + 1)/2⌉, a majority.

Failures tolerated: writes still succeed with up to n − w replicas unavailable; reads with up to n − r unavailable.

```text
n = 3, w = 2, r = 2: tolerates 1 unavailable node for both reads and writes
n = 5, w = 3, r = 3: tolerates 2
n = 5, w = 4, r = 2: reads tolerate 3, writes only 1 (read-heavy tuning)
n = 3, w = 3, r = 1: fast reads, but a single unavailable node blocks all writes
```

#### Worked example 4: quorum arithmetic checked by enumeration

The script enumerates every possible write set and read set to check the overlap claim, and computes the probability that a uniformly random read set misses a write that reached exactly w replicas: C(n − w, r) / C(n, r).

```python
from itertools import combinations
from math import comb

def always_overlap(n, w, r):
    nodes = range(n)
    return all(set(W) & set(R) for W in combinations(nodes, w) for R in combinations(nodes, r))

def p_stale(n, w, r):          # read set chosen uniformly, disjoint from the write set
    return comb(n - w, r) / comb(n, r) if n - w >= r else 0.0

for n, w, r in [(3, 2, 2), (3, 1, 3), (3, 1, 1), (5, 3, 3), (5, 2, 2), (5, 3, 2), (5, 4, 2), (5, 1, 5)]:
    print(f"n={n} w={w} r={r}  w+r>n: {w + r > n!s:5}  always overlap: {always_overlap(n, w, r)!s:5}"
          f"  P(read misses write)={p_stale(n, w, r):.3f}  tolerate write/read down: {n - w}/{n - r}")
```

Output:

```text
n=3 w=2 r=2  w+r>n: True   always overlap: True   P(read misses write)=0.000  tolerate write/read down: 1/1
n=3 w=1 r=3  w+r>n: True   always overlap: True   P(read misses write)=0.000  tolerate write/read down: 2/0
n=3 w=1 r=1  w+r>n: False  always overlap: False  P(read misses write)=0.667  tolerate write/read down: 2/2
n=5 w=3 r=3  w+r>n: True   always overlap: True   P(read misses write)=0.000  tolerate write/read down: 2/2
n=5 w=2 r=2  w+r>n: False  always overlap: False  P(read misses write)=0.300  tolerate write/read down: 3/3
n=5 w=3 r=2  w+r>n: False  always overlap: False  P(read misses write)=0.100  tolerate write/read down: 2/3
n=5 w=4 r=2  w+r>n: True   always overlap: True   P(read misses write)=0.000  tolerate write/read down: 1/3
n=5 w=1 r=5  w+r>n: True   always overlap: True   P(read misses write)=0.000  tolerate write/read down: 4/0
```

Check one by hand: n = 5, w = 2, r = 2. The read misses the write if both read nodes are among the 3 nodes not written: C(3, 2) / C(5, 2) = 3/10 = 0.3. "Always overlap" is True exactly when w + r > n, as the pigeonhole argument says. The probabilities are worst cases: in reality writes keep propagating to all n replicas, so the chance of a stale read shrinks with time after the write.

#### Limitations of quorum consistency

Even with w + r > n, stale reads are possible in edge cases, so quorums do **not** by themselves give linearizability ([chapter 10](10-consensus.md)):

- With a **sloppy quorum** (below), the w writes may land on nodes outside the r read nodes' set.
- Two **concurrent writes** must be ordered; with LWW by timestamp, a write can be lost because of clock skew.
- A write **concurrent with a read** may be visible on some replicas and not others; the read may return either.
- A write that succeeded on fewer than w replicas is reported as failed but is **not rolled back** on the replicas where it succeeded, so later reads may or may not return it.
- A node holding a new value fails and is **restored from a replica with an old value**, dropping the number of new copies below w.
- Even when everything works, timing edge cases exist (a reader may see a new value and a later reader the old one; see linearizability).

**Monitoring staleness** is harder than in leader-based systems: there is no fixed order of writes, so no single "replication lag" number; with read repair only, a rarely read value can stay stale indefinitely.

#### Sloppy quorums and hinted handoff

In a large cluster (more than n nodes), a network interruption may cut a client off from the n "home" nodes for a key while other nodes are reachable. Options: return errors for all requests that cannot reach a quorum, or accept writes anyway on reachable nodes that are not among the n home nodes. The latter is a **sloppy quorum**: writes and reads still require w and r successful responses, but those may include nodes outside the designated n. When the network is fixed, the temporary nodes forward the writes to the home nodes: **hinted handoff** (the write carries a "hint" naming its intended home node).

Sloppy quorums increase **write availability**, but even with w + r > n a read cannot be sure to see the latest value, because the latest value may be on temporary nodes outside the home set until handoff completes. It is an assurance of durability (the data is stored on w nodes somewhere), not of consistency. (Whether sloppy quorums are enabled by default differs between implementations.)

### Performance comparison

| | Single leader | Leaderless quorums |
|---|---|---|
| Write ordering | one total order at the leader | none; concurrent writes must be detected and resolved |
| Write latency | leader commit (+ synchronous followers) | the w-th fastest acknowledgment |
| Read latency | one replica | the r-th fastest response of the replicas queried |
| Slow replica | slows only the reads it serves (or all writes if it is the synchronous follower) | tolerated: wait only for the fastest r or w |
| Node failure | failover delay; writes unavailable until a new leader exists | no failover; operations continue as long as w or r replicas respond |

Example: five replicas would answer a read in 5, 7, 9, 40 and 120 ms. With r = 3 the read completes after the third-fastest response, 9 ms; the 40 ms and 120 ms stragglers do not matter. With r = 5 the read takes 120 ms. This tolerance of slow nodes is why leaderless designs have good tail latency in normal operation. The flip side: with correlated failures (a whole rack or region) many replicas are slow or down together and the r-th response comes from far away or not at all, so measure tail latency under realistic failure scenarios.

### Multi-region choices

Leaderless databases also handle multiple regions without multi-leader machinery: n counts replicas in all regions, and the configuration says how many replicas per region. Because a global majority may require cross-region round trips, systems offer region-aware consistency levels: for example Cassandra's `LOCAL_QUORUM` (a quorum of the replicas in the coordinator's region; fast, but not a global quorum) and `EACH_QUORUM` (a quorum in every region; slow). Writes are usually sent to all replicas everywhere, but the client waits only for its local quorum. So data placement, the replication factor per region, and the latency objective decide where requests go; a global majority may simply be remote.

### Identifying concurrency

Dynamo-style systems allow several clients to write the same key concurrently, so conflicts occur even with strict quorums, and also during read repair and hinted handoff. Network delays mean replicas can receive writes in **different orders**; if each replica just overwrites with what arrived last, replicas become permanently inconsistent. They must converge.

**What "concurrent" means.** Operation A **happens before** B if B knows about A, depends on A, or builds upon it. Two operations are **concurrent** if **neither happens before the other** (neither knew about the other). This is about knowledge, not physical time: two writes a second apart can be concurrent if the network delayed the information. Given two operations, exactly one holds: A before B, B before A, or concurrent.

- If B happened after A, B may overwrite A.
- If they are concurrent, there is a conflict to resolve.

**Last write wins** (the only conflict resolution in Cassandra, and an option in others) attaches a timestamp, picks the biggest, and discards the rest. It achieves convergence at the cost of durability: several writes may all have been acknowledged to clients, yet only one survives. Acceptable for caches or for data written once and never updated (e.g. use a UUID as the key so every write goes to a different key).

#### The version-number algorithm (single replica)

The server keeps, per key, a version number and the set of current values (**siblings**):

1. The server increments the version number on every write and stores it with the new value.
2. A client must **read before writing**; the server returns all current siblings and the latest version number.
3. When the client writes, it includes the **version number from its prior read** and must merge all the siblings it received into the new value.
4. On a write with version v, the server **overwrites all values with version ≤ v** (the client has seen and merged them) but **keeps values with version > v** (they were written concurrently).
5. A write without a version number is concurrent with everything; it overwrites nothing.

#### Worked example 5: the algorithm on a shared playlist

A phone and a laptop edit the same playlist key. Each write's response carries the new version and the current siblings, which the client merges (set union) before its next write.

```python
class Replica:
    """One key on one replica, using the version-number algorithm for concurrent writes."""
    def __init__(self):
        self.version = 0
        self.siblings = {}                 # version -> value

    def read(self):
        return self.version, list(self.siblings.values())

    def write(self, value, seen_version=0):
        self.version += 1
        # values the client had seen (version <= seen_version) are overwritten;
        # values with a higher version were written concurrently and are kept
        self.siblings = {v: x for v, x in self.siblings.items() if v > seen_version}
        self.siblings[self.version] = value
        return self.read()                 # the response carries version + siblings

def merge(siblings):                       # application-level merge: set union
    return sorted(set().union(*siblings))

r = Replica()
ver_p, sib_p = r.write({"jazz"})                    # phone, no prior read
print(1, {v: sorted(x) for v, x in r.siblings.items()})
ver_l, sib_l = r.write({"rock"})                    # laptop, no prior read
print(2, {v: sorted(x) for v, x in r.siblings.items()})
ver_p, sib_p = r.write({"jazz", "folk"}, ver_p)     # phone saw version 1
print(3, {v: sorted(x) for v, x in r.siblings.items()})
ver_l, sib_l = r.write(set(merge(sib_l)) | {"blues"}, ver_l)   # laptop saw version 2
print(4, {v: sorted(x) for v, x in r.siblings.items()})
ver_p, sib_p = r.write(set(merge(sib_p)) | {"pop"}, ver_p)     # phone saw version 3
print(5, {v: sorted(x) for v, x in r.siblings.items()})
print("read + merge:", merge(r.read()[1]))
```

Output:

```text
1 {1: ['jazz']}
2 {1: ['jazz'], 2: ['rock']}
3 {2: ['rock'], 3: ['folk', 'jazz']}
4 {3: ['folk', 'jazz'], 4: ['blues', 'jazz', 'rock']}
5 {4: ['blues', 'jazz', 'rock'], 5: ['folk', 'jazz', 'pop', 'rock']}
read + merge: ['blues', 'folk', 'jazz', 'pop', 'rock']
```

Step by step:

1. Phone writes {jazz} with no version: stored as version 1.
2. Laptop writes {rock} with no version: concurrent with version 1, so both are kept (versions 1 and 2). The response tells the laptop: version 2, siblings {jazz}, {rock}.
3. Phone writes {jazz, folk} with version 1 (it had seen only its own write): version 1 is overwritten, version 2 ({rock}) is kept because the phone had not seen it. Response: version 3, siblings {rock}, {jazz, folk}.
4. Laptop merges its siblings from step 2 into {jazz, rock}, adds blues, writes with version 2: versions ≤ 2 go, version 3 stays (concurrent). Now versions 3 and 4.
5. Phone merges its siblings from step 3 into {folk, jazz, rock}, adds pop, writes with version 3: version 3 goes, version 4 stays. Now versions 4 and 5.

No write was lost, and a final read-and-merge gives all five songs. Note the cost of union merging: **removals** are lost. If the laptop had removed jazz in step 4, the union with the phone's sibling would bring it back. Removals must be recorded as **tombstones** (or a CRDT such as an OR-set must be used).

#### Version vectors

With several replicas accepting writes, one version number is not enough. Each replica keeps its own counter, and the collection of counters from all replicas is a **version vector**. Replicas send it with values on reads and receive it back on writes, which lets the database distinguish overwrites from concurrent writes. (**Vector clocks** look similar but are used for ordering events in general; for detecting concurrent versions of one key, version vectors, or the refinement **dotted version vectors**, are the right tool.)

Comparison of two vectors a and b (missing entries count as 0):

```text
a ≤ b  iff  a[i] ≤ b[i] for every replica i
a happened before b  iff  a ≤ b and a ≠ b     (b may overwrite a)
a and b are concurrent  iff  neither a ≤ b nor b ≤ a    (siblings, must merge)
merge(a, b)[i] = max(a[i], b[i])
```

#### Worked example 6: comparing version vectors

Three replicas A, B, C hold one key.

1. A client writes via A: v1 = {A:1}.
2. B receives v1, then a client writes via B: v2 = {A:1, B:1}. Compare v1 and v2: 1 ≤ 1 and 0 ≤ 1, not equal → v1 happened before v2; v2 may replace v1.
3. Meanwhile a client writes via C without having seen v1: v3 = {C:1}. Compare v2 and v3: A: 1 > 0 but C: 0 < 1 → neither dominates → **concurrent**; keep both as siblings. (v1 and v3 are concurrent too.)
4. A client reads both siblings, merges the values, and writes back via A with merge(v2, v3) = {A:1, B:1, C:1}, then A increments its own entry: v4 = {A:2, B:1, C:1}. v4 dominates both v2 and v3, so the siblings can be discarded.

The lab vectors (2, 1) and (1, 2) are concurrent: the first is bigger in the first position, the second in the second. (3, 0, 2) vs (3, 1, 2): every entry ≤ and not equal → the first happened before the second. (All comparisons above were checked with a Python implementation.)

## Common mistakes / exam traps

- **"Synchronous replication prevents split brain."** Durability (the write exists on two nodes) and exclusive authority (only one node acts as leader) are separate; split brain needs fencing, terms/epochs or consensus.
- **"Asynchronous replication loses data only if the disk fails."** Any failover to a lagging follower discards acknowledged writes.
- **Copying data files of a running database** to bootstrap a follower without a consistent snapshot and its log position.
- **Statement-based replication with nondeterminism**: `NOW()`, `RAND()`, autoincrement order, triggers.
- **WAL shipping and upgrades**: byte-level logs tie followers to the leader's storage format and version.
- **Mixing up the lag anomalies.** Own write missing → read-your-writes. Data appears then disappears on refresh → monotonic reads. Effect before cause → consistent prefix.
- **"w + r > n means strongly consistent (linearizable)."** It only guarantees overlap of read and write sets under fixed membership; sloppy quorums, concurrent writes, partial failures and restores break the guarantee.
- **Failures tolerated**: writes tolerate n − w unavailable nodes and reads n − r, not n − w − r or similar.
- **Sloppy quorum = still consistent?** No: it improves write availability and durability, not read-after-write consistency.
- **"Concurrent" means "at the same time".** It means neither operation knew about the other.
- **LWW is a conflict resolution with no cost.** It silently discards acknowledged writes and depends on clocks.
- **Union-merging siblings** resurrects deleted items unless deletes are tombstones.
- **Comparing version vectors by their sums.** (2, 1) and (1, 2) both sum to 3 but are concurrent; (1, 1) vs (1, 3) is "happened before" though the sums differ by 2. Compare componentwise.
- **Multi-leader inside one datacenter** usually adds conflict complexity without a matching benefit.

## Takeaway

Specify acknowledgement, ordering, conflict handling, and session guarantees independently.

### Cheat sheet

```text
Why replicate     availability, latency (geography), read throughput
Single leader     all writes → leader → replication log → followers apply in order; no write conflicts
Sync / async      sync: durable on follower, blocks if it stalls; async: fast, loses acked writes on failover
                  semi-sync: one sync follower + async rest
New follower      consistent snapshot + its exact log position → copy → replay from that position
Follower crash    catch up from its last applied position
Failover          detect (timeout) → elect most up-to-date → reconfigure clients & old leader
Failover risks    lost async writes; reused autoincrement IDs seen by other systems; split brain
                  (fence with terms/epochs, fencing tokens); timeout too short/long
Log formats       statement (nondeterminism) | WAL shipping (storage/version coupled)
                  | logical row-based (insert row / delete key / update key+cols, commit) → CDC
Lag anomalies     read-your-writes: own writes visible   → read own data from leader / wait for write LSN
                  monotonic reads: never go back in time → same replica per user / track last seen LSN
                  consistent prefix: cause before effect  → related writes in one ordered log
Multi-leader      regions, offline devices, collaboration; topologies circular/star/all-to-all
Conflicts         avoid (home leader) | LWW (loses writes, clock skew) | merge | siblings for app/user
                  CRDTs (G-counter max per replica, PN-counter, OR-set, text) | OT (transform indexes)
Leaderless        write to n, wait for w; read r, take newest; read repair, anti-entropy (Merkle trees)
Quorum            w + r > n ⇒ read set ∩ write set ≠ ∅ ; tolerate n − w (write), n − r (read) failures
                  P(random read misses a w-node write) = C(n−w, r) / C(n, r)
Not linearizable  sloppy quorums, concurrent writes, read∥write, failed partial writes, restores
Sloppy quorum     accept on non-home nodes + hinted handoff: availability, not consistency
Latency           quorum op waits for the w-th / r-th fastest replica
Multi-region      LOCAL_QUORUM vs EACH_QUORUM style levels
Concurrency       A → B if B knew about A; concurrent if neither; version numbers per key:
                  overwrite versions ≤ client's version, keep higher (siblings)
Version vectors   one counter per replica; ≤ componentwise; neither ≤ ⇒ concurrent; merge = max
```

## Check yourself

**1.** Why does synchronously persisting a write on one follower not by itself prevent split brain?

**Solution.** Durability and exclusive authority are separate properties. Synchronous replication ensures the acknowledged write exists on a second node, so it survives the leader's crash. Split brain is about two nodes simultaneously believing they are leader and accepting conflicting writes, for example when a network partition makes the old leader look dead while it is still running. Preventing that needs a mechanism that makes leadership exclusive: elections with increasing terms, fencing tokens checked by storage, or shutting down the old leader.

**2.** A leaderless store has n = 5. Choose w and r so that (a) reads and writes each tolerate two unavailable replicas while still overlapping; (b) reads are as fast as possible while still overlapping. What does each choice cost?

**Solution.** (a) Need n − w ≥ 2 and n − r ≥ 2, i.e. w ≤ 3 and r ≤ 3, and w + r > 5. Only w = r = 3 works. Cost: each operation waits for the 3rd-fastest replica. (b) r = 1 requires w = 5 for overlap (1 + 5 > 5). Reads are answered by the fastest replica, but writes need every replica, so a single unavailable node makes all writes fail (writes tolerate 5 − 5 = 0 failures).

**3.** With n = 3, w = 1, r = 1 and a write that has so far reached exactly one replica, what is the probability that a read picking one replica at random returns stale data? What if r = 2?

**Solution.** r = 1: the read misses if it picks one of the 2 replicas not written: C(2,1)/C(3,1) = 2/3. r = 2: it misses only if both read replicas are among the 2 unwritten ones: C(2,2)/C(3,2) = 1/3. Now w + r = 3 = n, still not > n, so stale reads remain possible. r = 3 (w + r = 4 > 3) guarantees overlap.

**4.** Run the version-number algorithm on one key, starting empty: (i) client X writes "a" with no version; (ii) client Y writes "b" with no version; (iii) X writes "a+c" with the version returned by its write in (i); (iv) Y reads, merges all siblings and writes the merged value with the version from that read. What siblings exist after each step?

**Solution.** (i) {1: "a"}. (ii) No version, so nothing is overwritten: {1: "a", 2: "b"}. (iii) X's version is 1: overwrite version 1, keep 2: {2: "b", 3: "a+c"}. (iv) Y reads version 3 with siblings "b" and "a+c", merges them to something like "a+b+c", writes with version 3: everything ≤ 3 is overwritten: {4: "a+b+c"}. One value remains because Y's write was based on everything that existed.

**5.** Classify each pair of version vectors over replicas (A, B, C): (a) (2, 0, 1) vs (2, 1, 1); (b) (3, 1, 0) vs (2, 2, 0); (c) (1, 1, 1) vs (1, 1, 1); (d) (0, 4, 2) vs (1, 4, 2). Then give the merged vector for (b).

**Solution.** (a) every entry of the first ≤ the second and they differ → first happened before second. (b) A: 3 > 2, B: 1 < 2 → concurrent. (c) equal: the same version. (d) first ≤ second componentwise and they differ → first happened before second. Merge for (b) = (max(3,2), max(1,2), max(0,0)) = (3, 2, 0); the replica that writes the resolved value then increments its own entry.

**6.** For each scenario, name the violated guarantee and a fix: (a) a user changes their display name, the page reloads showing the old name; (b) a user sees a reply in a thread, refreshes and the reply is gone, refreshes again and it is back; (c) an observer sees "Yes, 3 pm works" before the message "Can we meet at 3 pm?" it replies to, which is stored on a different shard.

**Solution.** (a) Read-your-writes: read the user's own profile from the leader, or have the client send its last write's LSN and serve the read only from a replica that has applied it. (b) Monotonic reads: successive reads hit replicas with different lag; pin each user to one replica (hash of user ID) or have the client pass the highest LSN it has seen. (c) Consistent prefix reads: the two messages are causally related but replicated through independent shards; put a conversation's messages in the same shard/log, or track causal dependencies so the reply is not shown before what it depends on.

**7.** A MySQL-like leader with asynchronous replication has assigned order IDs up to 88,410 and acknowledged all of them. The only follower has applied up to order 88,402 when the leader's disk fails, and it is promoted. How many acknowledged orders are lost, and what happens to the next order placed?

**Solution.** Orders 88,403 to 88,410 are lost: 88,410 − 88,402 = 8 acknowledged writes. The promoted follower's autoincrement counter continues from 88,402, so the next order is assigned 88,403, an ID that customers, emails, caches or the payments system may already associate with a different, lost order. To prevent this: use semi-synchronous replication for order writes, generate IDs that cannot collide (e.g. UUIDs or IDs that include the leader's term), and do not publish IDs to other systems until the write is replicated.

**8.** Two nodes use last-write-wins with their local clocks. Node P's clock is 120 ms fast; node Q's is accurate. A client sets `colour = blue` through P at true time 1000 ms; another client sets `colour = green` through Q at true time 1080 ms. Which value survives, and how fast would P's clock have to be for a write through Q 200 ms later to still lose?

**Solution.** P stamps its write 1000 + 120 = 1120; Q stamps 1080. LWW keeps the larger timestamp, 1120, so blue survives although green was written 80 ms later in real time; green is silently discarded. In general a later write through Q at true time t + d loses whenever P's skew exceeds d; for d = 200 ms, P's clock would have to be more than 200 ms fast. (If both stamps were equal, a tiebreak such as node ID decides.)

**9.** Which of these statements are unsafe for statement-based replication, and why? (a) `UPDATE accounts SET balance = balance - 20 WHERE id = 7`; (b) `INSERT INTO log VALUES (NOW(), 'login')`; (c) `DELETE FROM sessions WHERE last_seen < '2026-12-01'`; (d) `UPDATE raffle SET winner = TRUE WHERE id = (SELECT id FROM entries ORDER BY RANDOM() LIMIT 1)`.

**Solution.** (a) Deterministic given the same prior state and order: safe (as long as statements are applied in the leader's order). (b) Unsafe: `NOW()` is evaluated separately on each replica, giving different timestamps (unless the leader substitutes a literal). (c) Safe: a fixed literal condition on replicated data. (d) Unsafe: `RANDOM()` picks a different winner on each replica. Row-based replication avoids all of this by logging the resulting row changes instead.

**10.** Replicas X, Y, Z of a G-counter have states X = {X: 4, Y: 1}, Y = {X: 2, Y: 3}, Z = {X: 4, Z: 2}. What value does each replica report before syncing, and what does every replica report after all states have been merged? Show that merging is order-independent.

**Solution.** Before syncing: X reports 4 + 1 = 5, Y reports 2 + 3 = 5, Z reports 4 + 2 = 6. Merge is the element-wise max: X entry max(4, 2, 4) = 4, Y entry max(1, 3, 0) = 3, Z entry max(0, 0, 2) = 2, giving {X: 4, Y: 3, Z: 2} with value 9. Max is commutative, associative and idempotent, so merge(merge(X, Y), Z) = merge(X, merge(Y, Z)) = merge(Z, Y, X), and applying a state twice changes nothing; every replica converges to 9 regardless of sync order.

## Paired lab

Compare replica version histories and retain concurrent siblings. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/06-replication.py)
- [Rust source](../examples/rust/06-replication.rs)
