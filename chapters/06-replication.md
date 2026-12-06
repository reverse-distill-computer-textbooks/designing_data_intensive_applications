# 6. Replication

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch06.html) by Martin Kleppmann and Chris Riccomini.

## One leader
A single leader orders writes; followers apply a log. This simplifies conflicts, but failover must prevent two authorities.
### Synchronous or asynchronous

Waiting for a durable follower makes an acknowledged write more likely to survive leader failure but adds latency and can block during disconnection. Asynchronous acknowledgement makes ordinary writes cheaper but permits loss after failover.
### Bootstrapping replicas

Copy a consistent snapshot at a known log position, then replay entries after that position. Taking a file copy while writes proceed without tracking progress can lose or double-apply changes.
### Node failure

A follower should catch up from its durable position. A promoted leader must coordinate a term change and fence old leaders; selecting the most responsive node is not enough.
### Replication log styles

Statements depend on deterministic execution; physical WAL can couple versions tightly; logical row changes decouple physical storage but must represent all changes needed for replication.
### Observing lag

Asynchronous followers may exhibit stale reads, moving backward across reads, or partial visibility of related writes. A green health check can coexist with hours of backlog.
### Limiting stale observations

Route read-after-write requests to the leader or wait for a follower to reach the client's write position. Session pinning preserves monotonic reads only while the selected replica can honor them.

## More than one leader

Accept writes independently at multiple replicas only with a policy for concurrent changes.
### Multiple regions

Local writes avoid interregional round trips; geographically separate leaders can accept conflicting reservations. Keep a single authority for capacity unless a safe allocation protocol exists.
### Offline and local-first

Queue edits on device and synchronize later. Use stable operation IDs and explicit conflict semantics; deletion and resurrection must have a policy.
### Conflicting modifications

Last-write-wins drops information and depends on ordering assumptions. Merge per field only if independent fields preserve application invariants; otherwise retain siblings or coordinate.

## No designated leader

Clients or coordinators contact multiple replicas, reconcile versions, and repair gaps.
### Writes with unavailable replicas

With fixed membership, r+w>n forces read and write sets to overlap; it does not alone provide linearizability. Sloppy quorums can put acknowledgements outside the normal replica set.
### Performance comparison

One leader gives one clear ordering point. Quorum reads may wait for several responses while tolerating a slow replica; measure tail effects under correlated failures.
### Multi-region choices

A majority can be remote, so partition placement, capacity, and latency objectives determine where to send requests.
### Identifying concurrency

Version vectors compare componentwise. Neither (2,1) nor (1,2) dominates the other, which indicates concurrency; an application must choose merge behavior.

## Takeaway

Specify acknowledgement, ordering, conflict handling, and session guarantees independently.

## Check yourself

Why does synchronously persisting a write on one follower not by itself prevent split brain? Answer: durability and exclusive authority are separate properties.

## Paired lab

Compare replica version histories and retain concurrent siblings. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/06-replication.py)
- [Rust source](../examples/rust/06-replication.rs)
