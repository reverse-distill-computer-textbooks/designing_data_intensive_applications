# 7. Sharding

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch07.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After working through this chapter you should be able to:

- Explain what sharding is, how it differs from (and combines with) replication, and when it is worth its cost.
- Compare key-range and hash sharding for a given workload: even spread, range scans, hot spots.
- Derive why `hash(key) mod N` moves about N/(N+1) of all keys when a node is added, and compare it with a fixed number of shards, dynamic splitting and consistent hashing (with numbers).
- Diagnose skew and hot keys and apply mitigations such as key salting, with the read-side cost they bring.
- Describe rebalancing (automatic vs manual) and the three request-routing designs, including coordination services and gossip.
- Contrast local (document-partitioned) and global (term-partitioned) secondary indexes: which side pays, reads or writes, and how much.

Vocabulary: a **shard** is one disjoint subset of the data. Other systems call the same thing a *partition*, *range*, *region* (HBase), *tablet* (Bigtable, Spanner), *vnode* (Cassandra, Riak) or *vBucket* (Couchbase). Each record (row, document, key-value pair) belongs to exactly one shard. The field that decides which shard is the **partition key** (or shard key).

## Benefits and costs
Sharding places disjoint portions on different nodes; replication makes copies. One solves capacity growth while the other addresses redundancy and possibly read scaling.

**Why shard.** One machine has a limit on disk, memory, CPU and write throughput. Splitting the data into shards lets each node store and serve only its part:

- *Storage scale*: a dataset larger than any one disk can still be held.
- *Write throughput*: writes to different shards proceed on different machines, whereas with replication alone every replica still has to apply every write.
- *Query parallelism*: a large analytic query can be split into per-shard pieces that run at the same time (the idea behind massively parallel processing, MPP, databases).

**Combining with replication.** In practice each shard is also replicated (Chapter 6). With leader-based replication, every shard has its own leader and followers, and one node is typically leader for some shards and follower for others. The two choices are mostly independent: the sharding scheme decides *which set of nodes* owns a key, and the replication scheme decides *how the copies within that set stay in sync*.

**Costs.**

- You must choose a partition key; a bad one creates hot spots that adding hardware does not fix.
- Queries that do not include the partition key must contact many or all shards.
- Transactions and constraints (uniqueness, foreign keys) that span shards need distributed coordination (Chapter 8's two-phase commit, Chapter 10's consensus) or are not offered at all.
- Rebalancing, routing and secondary indexes become distributed problems in their own right.

**Rule of thumb.** If a single (replicated) node can handle the data volume and write rate, do not shard: a single node gives you joins, transactions and constraints with no distributed coordination. Sharding is a scalability tool you adopt when you must, and many systems shard only their largest tables.

## Isolating tenants

Key by tenant for quota and migration boundaries, but plan how to subdivide one tenant larger than one shard. Scope access control independently of data placement.

A **multitenant** system (typically SaaS) serves many customers ("tenants") from shared infrastructure. Sharding by tenant (tenant ID as the partition key, or a whole database or shard per tenant) brings several benefits:

- **Resource isolation**: an expensive query by one tenant mainly slows its own shard, limiting "noisy neighbour" effects.
- **Permission isolation**: a bug in access control is less likely to leak one tenant's data to another when their data lives in separate shards or databases (but placement is not a substitute for real access checks).
- **Cell-based architecture**: group tenants into self-contained "cells" (application servers plus storage); a failure or bad deploy then affects one cell, not all customers.
- **Per-tenant operations**: back up, restore, export or delete one tenant's data (for example to honour a deletion request) without touching others.
- **Data residency**: place a tenant's shard in the region its regulations require.
- **Gradual rollout**: migrate schemas or roll out new versions tenant by tenant.

Limitations: a tenant that outgrows one shard needs a second-level split (for example `(tenant_id, user_id)` as the key); many tiny tenants each with their own shard waste per-shard overhead; and features that span tenants (global analytics, cross-tenant search) become cross-shard queries.

## Partitioning key-value data

A good partition key matches common operations and spreads projected load.

The goal is to spread **data and query load** evenly. If the split is uneven, the shards are **skewed**; a shard with disproportionately high load is a **hot spot**, and an individual key with very high load is a **hot key**. With perfect balance, n nodes give about n times the throughput of one; with all load on one shard, n nodes give the throughput of one.

Assigning records to nodes at random would balance perfectly but make reads impossible: you would not know which node to ask. So placement must be a deterministic function of the key. The two classic functions are key ranges and hashes.

### Range partitions

Range routing preserves ordered scans. Sequential timestamps can push all current writes into the final range.

**How it works.** Sort the key space and cut it into contiguous ranges, like the volumes of a printed encyclopedia: shard 1 holds keys `[min, "f")`, shard 2 `["f", "m")`, and so on. The boundaries need not be evenly spaced; they should follow the data's actual distribution (there are far more surnames starting with "S" than with "X"). Boundaries can be chosen by an administrator or automatically by the database. Within each shard, keys are kept sorted (for example in an LSM-tree or a B-tree, Chapter 4).

**Strength: range scans.** A query such as "all readings from sensor 42 between 10:00 and 11:00" touches only the shards whose ranges overlap the interval, often just one.

**Weakness: access-pattern hot spots.** If the key is a timestamp, all writes for "now" go to the shard holding the latest range, while the others sit idle. The fix is a **compound key** whose first component spreads the load: `(sensor_id, timestamp)` spreads writes across sensors, while a scan for one sensor over a time interval stays one contiguous range. The price: a scan over *all* sensors for a time interval becomes one range query per sensor.

**Rebalancing by dynamic splitting.** Range-sharded systems (HBase regions, Bigtable tablets, MongoDB range chunks, the "ranges" of CockroachDB-style systems) usually split shards automatically:

- When a shard grows past a configured size, split it at a middle key into two shards of about half the size; one half can then be moved to another node.
- When a shard shrinks (after many deletes), merge it with a neighbour.
- Some systems also split on **load**, not just size, so a small but busy range can be divided.

Advantage: the number of shards adapts to the data volume, so each shard stays within a bounded size. Caveat: an empty database starts with a single shard, so all early writes hit one node until the first split; **pre-splitting** (configuring initial boundaries from a sample of expected keys) avoids this.

### Hash partitions

Stable hashing scatters sequential keys, but range scans need wider fan-out. Avoid runtime hashes that change across processes or language versions.

**How it works.** Apply a hash function to the key and assign the key according to its hash. A good hash maps similar inputs (such as consecutive timestamps) to apparently random, uniformly distributed outputs, so load spreads evenly even when the keys themselves are clustered.

**Choose a stable hash.** The function must give the same result in every process, on every machine and in every software version. Cryptographic strength is not needed (MD5 or Murmur3 are common choices), but determinism is. Language built-ins are often unsuitable: Python's `hash()` for strings is randomized per process (controlled by `PYTHONHASHSEED`), and identity-based hash codes in many runtimes differ between processes.

**Cost: no efficient range scans by key.** Adjacent keys land on unrelated shards, so a range query must ask every shard. A middle ground is a compound primary key where only the first column is hashed and the remaining columns sort the data within the shard (Cassandra's partition key plus clustering columns): with `(user_id, post_timestamp)`, `user_id` is hashed to pick the shard, and "all posts by user U in March" is then a range scan on one shard.

Having hashed a key, there are several ways to map the hash value to a node. The choice determines how much data moves when the cluster changes size.

#### Hash mod N, and why it rebalances badly

The obvious mapping is `node = hash(key) mod N` for N nodes. It balances well while N is fixed, but changing N reassigns almost everything.

Derivation (assume hash values are uniformly random). A key stays put when growing from N to N+1 nodes exactly when `h mod N = h mod (N+1)`. Because N and N+1 are coprime, the pair `(h mod N, h mod (N+1))` repeats with period N(N+1), so it is enough to count residues r in `0 … N(N+1) − 1`:

```text
Suppose r mod N = r mod (N+1) = b.
Then r − b is divisible by N and by N+1, hence by N(N+1).
Since 0 ≤ r − b < N(N+1), we get r − b = 0, i.e. r = b < N.
So exactly N of the N(N+1) residues keep their node.

fraction that stays = N / (N(N+1)) = 1/(N+1)
fraction that moves = 1 − 1/(N+1) = N/(N+1)
```

The *minimum* any scheme must move to rebalance onto N+1 equal nodes is the new node's fair share, 1/(N+1). Mod N moves N/(N+1) instead, which is N times the minimum. Going from 4 to 5 nodes moves 80% of keys where 20% would do; from 10 to 11 nodes, about 90.9% where 9.1% would do.

#### Fixed number of shards

Create many more shards than nodes from the start, for example 1,000 shards on 10 nodes (100 each). Keys map to shards with `shard = hash(key) mod 1000`, and that mapping **never changes**. Only the shard-to-node assignment changes:

- *Adding a node*: the new node takes a few shards from every existing node until all are roughly equal again. Whole shards move; no key changes shard.
- *Removing a node*: its shards are distributed among the rest.
- *Heterogeneous hardware*: give a more powerful node more shards.

The amount moved is close to the minimum, since only the whole shards making up the new node's share are transferred (see Worked example 1). Elasticsearch, Riak and Couchbase follow this style.

Trade-offs:

- The number of shards is fixed at creation (changing it is a heavy operation), so it caps the maximum number of nodes, and it must be chosen with future growth in mind.
- Shard size grows with the total data. If shards are too large, moving one takes a long time; if there are too many small ones, per-shard overhead (files, metadata, open handles) dominates. A fixed count is hardest to choose when the dataset size varies widely over time.

#### Hash-range sharding with dynamic splitting

Combine the two schemes: hash the key, then shard by **ranges of hash values**, splitting a range when it grows too large exactly as in dynamic range sharding. The hash scatters sequential keys; dynamic splitting keeps shard size bounded without picking a shard count in advance. MongoDB's hashed sharding and several distributed databases (DynamoDB and YugabyteDB among them) work along these lines. The cost is the usual hash cost: no range scans by the original key.

#### Consistent hashing

**Consistent hashing** (from Karger and colleagues' 1997 work on web caching) is a family of hash-to-node mappings with two properties: keys are spread roughly evenly over nodes, and when a node is added or removed only about 1/N of keys move, and they move only to (or from) the changed node.

The classic construction is the **hash ring**:

1. Map hash values onto a circle (for example 0 … 2⁶⁴ − 1, wrapping around).
2. Hash each node to one or more points on the circle ("tokens").
3. A key belongs to the first node token clockwise from the key's hash.
4. Adding a node inserts new tokens; each new token takes over only the arc between it and the preceding token. Keys elsewhere do not move.

With only one token per node, arc lengths vary wildly, so some nodes own several times their share. The fix is **virtual nodes**: give each physical node many tokens (Cassandra's vnodes), so each node owns many small arcs. With many tokens, each node's total arc approaches 1/N and a new node takes a little from every existing node. Worked example 2 implements a ring and measures both effects.

Other consistent-hashing algorithms (companion material): **rendezvous (highest-random-weight) hashing** assigns a key to the node n maximizing `hash(key, n)`; adding a node moves only the keys for which the new node now wins (the paired lab uses it). **Jump consistent hash** computes a bucket number from the key and N in a few arithmetic steps with no ring at all, but only supports adding or removing the highest-numbered bucket.

Terminology trap: "consistent" here has nothing to do with consistency in the replication or ACID sense; it only means placement stays stable.

### Skew and hot keys

Hashing spreads keys, not operations on one key. Cache a hot read; split a commutative count across salts and sum reads; do not split a state machine that needs one order.

Hashing helps when many keys share the load. It cannot help when **one key** receives a large share of requests: every request for that key hashes to the same value, hence the same shard. Classic example: a celebrity with millions of followers posts, and every like, reply and view hits the record keyed by that post or user.

Mitigations:

- **Caching** for read-heavy hot keys: serve repeated reads from a cache or extra read replicas.
- **Key salting (key splitting)** for write-heavy hot keys: append a small random suffix, e.g. write to `post:123#00` … `post:123#99`. The hundred sub-keys hash to different shards, spreading the writes. Cost: every read must fetch all sub-keys and combine them, and you need bookkeeping to know which keys are salted, so salt only keys known to be hot. Salting is safe only for updates that can be merged: counters and sums (addition is commutative and associative), maxima, sets of likes, appended events. It is not safe for a record whose updates must be applied in one order (a balance with an overdraft check, a state machine), because no single sub-key then sees every update.
- **Load-based splitting and heat management**: some systems detect hot ranges and split or move them automatically; a single key, however, cannot be split by the database without application help.
- **Rate limiting or queueing** at the hot key, accepting that its throughput is bounded by one shard.

Skew also appears without a single hot key: compound keys with a skewed first component (one giant tenant), uneven data sizes per key, or time-based ranges.

## Moving partitions

Assign many logical shards to physical nodes so adding a node means moving some assignments rather than changing every key's destination. Protect both read routing and writes during cutover with versioned ownership.

**Rebalancing** means moving load from one node to another, triggered by more data, more queries, added machines or failed machines. Minimum requirements:

1. After rebalancing, load (storage, reads, writes) is shared fairly.
2. The database keeps accepting reads and writes while rebalancing happens.
3. No more data than necessary is moved, to save network and disk I/O.

A typical shard move: copy a snapshot of the shard to the target, stream the changes made during the copy (like bootstrapping a follower, Chapter 6), then switch ownership at a recorded version, so that routers send new requests to the target and the old owner rejects writes it no longer owns. Versioned (epoch-numbered) ownership prevents two nodes from both accepting writes for the same shard during the cutover (compare fencing tokens, Chapter 9).

#### Automatic vs manual rebalancing

- **Fully automatic**: the system decides when and what to move. Convenient, but rebalancing is expensive (it moves lots of data and loads the network and the nodes involved), and automation combined with automatic failure detection can be dangerous: an overloaded node responds slowly, others declare it dead, rebalancing moves its load onto the remaining nodes, which become overloaded in turn, so a slowdown becomes a cascading failure.
- **Fully manual**: an administrator configures the assignment. Slow to react, but no surprises.
- **Middle ground** (common): the system *suggests* a new assignment and an operator approves it, or automation runs within limits (rate-limited moves, no moves during incidents).

Cloud-managed and serverless databases increasingly rebalance automatically, often splitting on load, because the provider has the operational tooling to make it safe.

## Routing

Clients, proxies, or contacted nodes can route by a partition map. Refresh stale maps after a redirect and bound retries while migrations occur.

**Request routing** (an instance of *service discovery*) answers: given a key, which node (IP address and port) should a client talk to, given that shards move? Three designs:

1. **Any node forwards**: the client contacts any node (for example via a round-robin load balancer); if that node does not own the shard, it forwards the request and relays the reply.
2. **Routing tier**: a shard-aware proxy layer receives all requests and forwards each to the right node; it stores no data itself (MongoDB's `mongos` routers are an example).
3. **Shard-aware clients**: the client library knows the assignment and connects directly to the owner, saving a hop.

In all three, someone must learn about assignment changes. Two common mechanisms:

- **Coordination service** (ZooKeeper, etcd): a small, consensus-replicated store (Chapter 10) holds the authoritative shard → node map. Nodes register themselves; routers or clients **subscribe** (watch) and are notified on changes. HBase and SolrCloud use ZooKeeper this way, Kafka did historically before moving to its own built-in consensus, and MongoDB's config servers play the same role.
- **Gossip protocol**: nodes exchange cluster-state changes peer to peer; each node eventually learns the full map and can forward requests (design 1). Cassandra and Riak work this way. No external dependency, but nodes may briefly disagree about ownership.

Even with notifications, a router's map can be stale. Owners must therefore check each request against their current ownership and reply "wrong shard / moved" with the new owner or map version, so the router refreshes and retries, with a bound on retries while a migration is in progress. Clients still need to find node IP addresses in the first place; DNS is often enough for that, since addresses change slowly.

## Secondary access paths

A lookup on attributes other than the partition key requires a distributed index or fan-out.

A **secondary index** finds records by a value other than the primary key, such as "all cars whose colour is red" or "all orders with status = shipped". It does not identify a record uniquely, and its entries do not map neatly onto the shards of the primary data. There are two ways to shard a secondary index.

### Local index

Each shard updates its local index with its records. Query fan-out is cheap only with enough selectivity, known target shards, or limited shard count.

A **local index** (also called *document-partitioned*) is maintained per shard and covers only the records in that shard. Shard 3's index for `colour = red` lists only the red cars stored on shard 3.

- **Writes are cheap and local**: adding, updating or deleting a record touches only the shard holding it, and the index update can share a local transaction with the record, so the index is never out of date.
- **Reads require scatter/gather**: unless the query also restricts the partition key, a query on `colour = red` must be sent to *all* shards and the results merged. Cost grows with the shard count, and the query is as slow as the slowest shard: with n shards each having a 1% chance of a slow (above-p99) response, the chance that the whole query is slow is `1 − 0.99ⁿ` (tail-latency amplification, Chapter 2). Adding shards adds storage and write capacity but not throughput for such queries, because every shard processes every query.

Many document stores, search engines and wide-column stores use local indexes (MongoDB, Cassandra and Elasticsearch, for example). This works well when queries usually include the partition key or the shard count is modest.

### Global index

Index entries are independently partitioned by indexed value. Updates may require remote coordination or asynchronous lag; validate an index result against authoritative state when necessary.

A **global index** (also called *term-partitioned*) covers all the data but is itself sharded **by the indexed value (the term)**, independently of the primary data. For example, index entries for colours `a…r` live on index shard 0 and `s…z` on index shard 1, so `colour:red` (all red cars from every data shard) sits on shard 0. The index can be partitioned by term range (supporting range queries such as `price BETWEEN 10 AND 20`) or by hash of the term (more even load).

- **Reads are efficient**: a query for one term goes to the one index shard holding it, rather than to every shard. (If the list of matches is long, fetching the matching records may still touch many data shards, and a query combining several terms may need several index shards.)
- **Writes are expensive**: writing one record may update index entries for several terms, which live on different shards. Keeping the index exactly in sync would require a distributed transaction across those shards on every write.
- **So global indexes are often updated asynchronously**: a read just after a write may not see the change in the index. Amazon DynamoDB's global secondary indexes, for example, are updated asynchronously and are eventually consistent; distributed SQL databases that keep global indexes transactionally consistent pay with cross-shard commits.

Because an asynchronous index can be stale, validate an index hit against the authoritative record when correctness matters (re-check that the car really is red).

## Worked examples

### Worked example 1: rebalancing arithmetic

A cluster has 10 nodes holding 1 TB of data, spread evenly. One node is added. How much data moves under each scheme?

**Hash mod N (10 → 11).** Fraction moved = N/(N+1) = 10/11 ≈ 0.909, so about **909 GB** is transferred. The new node ends up with only 1/11 ≈ 91 GB; the remaining ≈ 818 GB of traffic is data shuffling between *old* nodes.

**Fixed 1,000 shards.** Before: 100 shards per node. The fair share afterwards is 1000/11 ≈ 90.9 shards. The new node takes 9 shards from each of the 10 old nodes, i.e. 90 shards, leaving the old nodes with 91 each and the new node with 90 (all within one shard of fair). Data moved = 90/1000 × 1 TB = **90 GB**, about 9% (the minimum possible is 1/11 ≈ 9.1%, about 91 GB; the difference is just rounding to whole shards). That is roughly ten times less traffic than mod N.

**Check:** 10 × 91 + 90 = 1000 shards. ✓ (Simulated in Python: assign shard s to node s mod 10, then move 9 shards from each node to node 10; the counts came out as ten nodes with 91 and one with 90.)

**Dynamic splitting.** Suppose each shard splits when it exceeds 10 GB. A shard reaching 10 GB becomes two shards of about 5 GB. With 1 TB of data there are at least 100 shards (each ≤ 10 GB) and at most about 200 (each ≥ 5 GB right after a split, before it grows). The shard count tracks the data size: at 2 TB there are about twice as many.

### Worked example 2: consistent hashing in Python, measured

The script builds a hash ring with optional virtual nodes, places 100,000 keys on 4 nodes, adds a fifth node, and measures (a) the fraction of keys that moved, (b) whether keys moved only to the new node, and (c) how even the final load is. It compares the result with hash mod N.

```python
import hashlib, bisect

def h64(s):
    return int.from_bytes(hashlib.md5(s.encode()).digest()[:8], "big")

class Ring:
    def __init__(self, nodes, vnodes=1):
        self.vnodes = vnodes
        self.points = []          # sorted list of (token, node)
        for n in nodes:
            self.add(n)
    def add(self, node):
        for i in range(self.vnodes):
            bisect.insort(self.points, (h64(f"{node}#{i}"), node))
    def lookup(self, key):        # first token clockwise from hash(key)
        t = h64(key)
        i = bisect.bisect_right(self.points, (t, chr(0x10FFFF)))
        return self.points[i % len(self.points)][1]

keys = [f"user:{i}" for i in range(100_000)]

mod_moved = sum(h64(k) % 4 != h64(k) % 5 for k in keys) / len(keys)
print(f"mod N, 4->5 nodes: moved {mod_moved:.3f} (theory 4/5 = 0.800)")

for v in (1, 100):
    r = Ring(["A", "B", "C", "D"], v)
    before = {k: r.lookup(k) for k in keys}
    r.add("E")
    after = {k: r.lookup(k) for k in keys}
    moved = [k for k in keys if before[k] != after[k]]
    assert all(after[k] == "E" for k in moved)   # keys only move TO the new node
    counts = {n: sum(1 for k in keys if after[k] == n) for n in "ABCDE"}
    print(f"ring vnodes={v:3d}: moved {len(moved)/len(keys):.3f} (ideal 0.200); "
          f"load after = {counts}; max/mean = {max(counts.values())/(len(keys)/5):.2f}")
```

Output (deterministic, because MD5 is stable across runs and machines):

```text
mod N, 4->5 nodes: moved 0.799 (theory 4/5 = 0.800)
ring vnodes=  1: moved 0.173 (ideal 0.200); load after = {'A': 3057, 'B': 1332, 'C': 40206, 'D': 38099, 'E': 17306}; max/mean = 2.01
ring vnodes=100: moved 0.196 (ideal 0.200); load after = {'A': 20650, 'B': 22505, 'C': 19535, 'D': 17749, 'E': 19561}; max/mean = 1.13
```

Reading the result:

- Mod N moved 79.9% of keys, matching the derived 4/5.
- The ring moved only keys that now belong to E (the assertion passed), about 1/5 of them, as consistent hashing promises. With one token, the amount moved depends on where E's single token happens to land (17.3%, not exactly 20%).
- With one token per node the load is badly skewed: node C holds 40% of keys and node B 1.3%, and the busiest node carries about 2× the mean. With 100 virtual nodes per physical node the busiest node carries 1.13× the mean, and E took about 20% spread across many small arcs, i.e. a little from every old node. More tokens give better balance (the relative spread shrinks roughly like 1/√tokens), at the cost of a larger routing table.

### Worked example 3: salting a hot key, and the cost of scatter/gather

A post's like counter receives 50,000 increments per second at peak. Each shard can sustain about 10,000 writes per second.

1. Unsalted: all 50,000 writes/s go to one shard, five times its capacity. Adding shards does not help, since the key still hashes to one place.
2. Salt with s suffixes: each sub-key receives 50,000/s writes per second. We need 50,000/s ≤ 10,000, so s ≥ 5. Choose s = 10 for headroom: 5,000 writes/s per sub-key (provided the 10 sub-keys land on distinct shards, which hashing makes likely but does not guarantee).
3. Read cost: reading the like count now needs 10 sub-key reads, summed. If 2,000 reads/s hit the counter, that becomes 20,000 sub-key reads/s; caching the summed value for a second or two removes most of them.

Scatter/gather tail latency: suppose each shard answers slower than its p99 with probability 0.01, independently. A query sent to n shards is slow if any one shard is slow:

```text
P(slow) = 1 − 0.99ⁿ
n = 10   → 1 − 0.9044 = 0.0956  (≈ 9.6% of queries)
n = 20   → 0.1821
n = 50   → 0.3950
n = 100  → 0.6340
```

So a local-index query fanned out to 100 shards gets a p99-slow response on about 63% of requests, which is why heavy fan-out favours global indexes or queries that include the partition key.

## Common mistakes / exam traps

- **Confusing sharding with replication.** Sharding splits data (each record on one shard); replication copies it. Most real systems do both.
- **"Hash sharding removes hot spots."** It removes hot spots caused by a skewed *key distribution*, not those caused by one *hot key*.
- **"Consistent hashing" ≠ consistency.** It is a placement scheme; it says nothing about linearizability or ACID.
- **"Hash mod N moves 1/N of keys."** Wrong: it moves N/(N+1). The 1/(N+1) figure is what a good scheme moves.
- **Using a process-local hash** (such as Python's built-in `hash()` on strings) for placement: different processes disagree about where keys live.
- **Forgetting that range sharding on a timestamp creates a write hot spot** on the newest range; fix with a compound key whose first part spreads load.
- **Thinking a fixed number of shards can grow forever.** The count caps the number of nodes and must be chosen up front; shard size grows with the data.
- **Salting everything.** Salting multiplies read cost; apply it only to known hot keys and only to mergeable (commutative, associative) updates.
- **Mixing up which index pays where.** Local index: cheap writes, scatter/gather reads. Global index: targeted reads, multi-shard (often asynchronous) writes.
- **Assuming a global index is always up to date.** Many are asynchronous; reads right after a write may miss it.
- **"Automatic rebalancing is always better."** Combined with automatic failure detection it can cause cascading overload; many systems keep a human in the loop.

## Takeaway

Design key placement, migration, and secondary access together, and expect work to be nonuniform.

Cheat sheet:

| Scheme | Key → shard | Range scans by key | Adding a node moves | Main risk |
|---|---|---|---|---|
| Key range (dynamic split) | sorted ranges, split when big | yes | split halves only | sequential-key hot spot; an empty DB starts with one shard |
| hash mod N (nodes) | `h mod N` | no | N/(N+1) of data | massive reshuffle |
| Fixed shard count | `h mod S`, S ≫ N, shards assigned to nodes | no | ≈ 1/(N+1), as whole shards | S chosen up front; shard size grows |
| Hash range (dynamic split) | ranges of `h`, split when big | no | split halves only | no key-range scans |
| Consistent hashing (ring + vnodes) | first token clockwise | no | ≈ 1/(N+1), only to the new node | uneven arcs without vnodes |

- Hot key: cache reads; salt mergeable writes (reads then fan out to every salt).
- Rebalancing: fair load, stay online, move the minimum; automatic vs manual vs operator-approved.
- Routing: any node forwards / routing tier / shard-aware client; the map lives in a coordination service (ZooKeeper, etcd) or spreads by gossip; owners reject requests routed by a stale map.
- Local index: write 1 shard, read all shards (`1 − 0.99ⁿ` tail amplification). Global index: read 1 index shard, write several (often asynchronously).

## Check yourself

With keys storing a customer ID and one celebrity customer doing 30% of requests, why won't adding shard count automatically fix load? Answer: deterministic routing still sends the hot key to one shard.

The practice problems below extend this check.

**Problem 1 (recall).** Name two benefits of sharding by tenant in a SaaS system and one problem it creates.

**Solution.** Benefits (any two): resource isolation (a heavy tenant mainly loads its own shard), permission isolation (bugs are less likely to mix tenants' data), per-tenant backup/restore/deletion, data residency per region, cell-based fault containment, gradual per-tenant rollouts. Problems: one tenant may outgrow a shard and need a second-level key; many tiny tenants waste per-shard overhead; cross-tenant queries become scatter/gather.

**Problem 2 (derivation).** A cache cluster uses `node = hash(url) mod N`. It grows from 7 to 8 nodes. What fraction of cached URLs now map to a different node, and what fraction is the minimum any scheme must move? What does this mean for the hit rate just after the change?

**Solution.** Moved fraction = N/(N+1) = 7/8 = 87.5% (checked by counting residues 0…55: 49 of 56 change node). Minimum = the new node's share = 1/8 = 12.5%. Just after the change about 87.5% of lookups go to a node that does not hold the entry, so the hit rate falls to roughly 12.5% of its former value and the backend sees a burst of misses. With consistent hashing only about 12.5% of keys would miss.

**Problem 3 (design).** An IoT system stores readings keyed by `timestamp`, range-sharded. Writes arrive at 200,000 per second; dashboards ask "sensor X, last hour". What goes wrong, and what key would you use?

**Solution.** All current writes have the latest timestamps and go to the single shard owning the newest range: a write hot spot while the other shards are idle. Use the compound key `(sensor_id, timestamp)`: either range-shard on it (writes spread across sensors; "sensor X, last hour" is one contiguous range) or hash `sensor_id` and sort by timestamp within the shard. Trade-off: "all sensors, last hour" must query every sensor's range, i.e. every shard.

**Problem 4 (arithmetic).** A database has 512 fixed shards on 8 nodes. Two nodes are added at once. How many shards does each node own afterwards, and what fraction of the data moved? Compare with hash mod N.

**Solution.** Before: 512/8 = 64 per node. After: 512/10 = 51.2, so eight nodes get 51 and two get 52 (8·51 + 2·52 = 408 + 104 = 512 ✓). One assignment: each of the eight old nodes gives up 13 shards (64 → 51), 104 in total, and the two new nodes take 52 each. Moved = 104/512 ≈ 20.3%, essentially the minimum 2/10 = 20%. Hash mod N from 8 to 10 nodes: a key stays only if `h mod 8 = h mod 10`. These moduli are not coprime, so use the period lcm(8,10) = 40. If r mod 8 = r mod 10 = b, then r − b is divisible by 40, so r = b < 8: 8 of 40 residues stay, i.e. 20% stay and **80% move**, four times as much.

**Problem 5 (consistent hashing).** In a ring with one token per node, node B fails. Which keys move, to where, and what problem does that create? How do virtual nodes help?

**Solution.** Only B's keys move, and all of them go to the owner of the next token clockwise, a single neighbour, which suddenly carries its own load plus B's (possibly doubling it). With many virtual nodes per physical node, each of B's many small arcs is taken over by whichever node owns the next token, so B's load spreads across almost all surviving nodes; the ring's load is also more even to begin with (Worked example 2: max/mean 2.01 with one token vs 1.13 with 100).

**Problem 6 (hot key).** A "global trending score" record is updated by every request with `score = max(score, new_value)`. Another record, `seat_inventory` for a concert, is decremented only if positive. Which one can be salted, and why?

**Solution.** The trending score can be salted: `max` is commutative and associative, so each salted sub-key keeps the max of its own updates and a read takes the max over all sub-keys, giving the same answer. The seat inventory cannot be naively salted: "decrement if positive" depends on the global current value, and splitting it across sub-keys loses the single place that sees every decrement. (You could pre-allocate seats to sub-keys as separate quotas, but that changes the semantics: one sub-key can sell out while others still have seats.)

**Problem 7 (secondary indexes).** An e-commerce site has 40 shards keyed by `product_id`. 95% of queries are "products in category C"; each product has one category. Compare local and global category indexes in shards contacted per query and per write.

**Solution.** Local: each query goes to all 40 shards (40 requests, merged), and if each shard is slow with probability 0.01, a query is slow with probability 1 − 0.99⁴⁰ ≈ 0.331. Each write updates only its own shard, synchronously and consistently. Global (sharded by category): a query goes to 1 index shard (plus fetches of the matching products, which may be spread across data shards). Each write touches the product's data shard plus the index shard for its category (and on a category change, the old category's index shard too): 2–3 shards per write, kept consistent only with a distributed transaction, or else updated asynchronously. With a 95% read-by-category workload, the global index is the better fit, if slightly stale category listings are acceptable.

**Problem 8 (routing and rebalancing).** During a shard move, a router with a stale map sends a write for key k to the old owner after ownership was transferred. What must happen so that no write is lost or applied twice? Why might fully automatic rebalancing make an overload incident worse?

**Solution.** The old owner must check the request's shard against its current ownership (at a versioned epoch) and refuse it with a "moved" reply naming the new owner or map version. The router refreshes its map (from the coordination service or a gossip peer) and retries at the new owner, within a retry bound. If a client retries a write whose outcome is unknown, an idempotency key prevents double application. As for automatic rebalancing: with automatic failure detection, an overloaded node responds slowly and is declared dead, its shards move onto other nodes, those become overloaded and slow too, and the cycle repeats, turning one hot node into a cluster-wide outage. Requiring operator approval or rate-limiting moves breaks the feedback loop.

## Paired lab

Compare changes in placement under modulo hashing and rendezvous hashing. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/07-sharding.py)
- [Rust source](../examples/rust/07-sharding.rs)
