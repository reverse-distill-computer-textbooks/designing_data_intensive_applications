# 7. Sharding

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch07.html) by Martin Kleppmann and Chris Riccomini.

## Benefits and costs
Sharding places disjoint portions on different nodes; replication makes copies. One solves capacity growth while the other addresses redundancy and possibly read scaling.

## Isolating tenants

Key by tenant for quota and migration boundaries, but plan how to subdivide one tenant larger than one shard. Scope access control independently of data placement.

## Partitioning key-value data

A good partition key matches common operations and spreads projected load.
### Range partitions

Range routing preserves ordered scans. Sequential timestamps can push all current writes into the final range.
### Hash partitions

Stable hashing scatters sequential keys, but range scans need wider fan-out. Avoid runtime hashes that change across processes or language versions.
### Skew and hot keys

Hashing spreads keys, not operations on one key. Cache a hot read; split a commutative count across salts and sum reads; do not split a state machine that needs one order.

## Moving partitions

Assign many logical shards to physical nodes so adding a node means moving some assignments rather than changing every key's destination. Protect both read routing and writes during cutover with versioned ownership.

## Routing

Clients, proxies, or contacted nodes can route by a partition map. Refresh stale maps after a redirect and bound retries while migrations occur.

## Secondary access paths

A lookup on attributes other than the partition key requires a distributed index or fan-out.
### Local index

Each shard updates its local index with its records. Query fan-out is cheap only with enough selectivity, known target shards, or limited shard count.
### Global index

Index entries are independently partitioned by indexed value. Updates may require remote coordination or asynchronous lag; validate an index result against authoritative state when necessary.

## Takeaway

Design key placement, migration, and secondary access together, and expect work to be nonuniform.

## Check yourself

With keys storing a customer ID and one celebrity customer doing 30% of requests, why won't adding shard count automatically fix load? Answer: deterministic routing still sends the hot key to one shard.

## Paired lab

Compare changes in placement under modulo hashing and rendezvous hashing. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/07-sharding.py)
- [Rust source](../examples/rust/07-sharding.rs)
