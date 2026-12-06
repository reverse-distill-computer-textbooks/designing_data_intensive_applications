# 4. Storage and Retrieval

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch04.html) by Martin Kleppmann and Chris Riccomini.

## Transactional indexes
A primary lookup, prefix-range scan, and full table scan impose different storage costs.
### Appending and compacting

An append log avoids in-place overwrites; an index finds the newest record. Sorted runs let range reads and merges proceed sequentially. A tombstone must survive until all older versions it masks are known to be gone.
### B-tree pages

A B-tree finds a leaf by following separator keys through bounded-size pages. Splits control page overflow; write-ahead logging or copy-on-write supports crash recovery.
### Tree versus LSM workload

B-trees typically make point lookup paths more predictable. LSMs batch writes and trade merges for write amplification and variable latency. Compare real workload with sustained compactions, not a short empty-store benchmark.
### Compound and secondary keys

A composite index on (tenant, time) serves one tenant's time interval well but not a query on time alone. A nonunique secondary index maps a value to multiple primary keys.
### Covering indexes

Including projected fields can avoid a second table lookup. Carrying wide values increases index footprint and write cost.
### In-memory state

Memory can make access fast, not inherently durable. Specify how logs, snapshots, and replica acknowledgments recover accepted writes.

## Analytical storage

Cost is dominated by bytes scanned, decoded, and shuffled rather than primary-key probe depth.
### Cloud warehouse layouts

Compute can read immutable files in shared object storage. Partition pruning, data clustering, and avoiding tiny files often matter more than adding workers.
### Column-oriented layouts

Store each column together so projections touch fewer bytes and adjacent values compress. Updates may rewrite whole chunks or create deltas.
### Compiled and vectorized execution

Compilation can fuse operators; vectorization amortizes dispatch by operating on batches. Neither fixes unselective scans or expensive remote transfers.
### Materialized aggregates

Precompute frequent groupings when freshness and storage budgets permit. A daily count alone cannot answer an exact distinct-customer count across days.

## Specialized search indexes

Different predicates define different neighborhoods; no single ordering handles all of them well.
### Token retrieval

An inverted index maps terms to documents and optional positions. Phrase queries need positions; tokenization and stemming change what a search matches.
### Embedding retrieval

Similarity indexes approximate nearest results under a specified distance. Evaluate recall versus exact top-k, latency, and update behavior on the target corpus.

## Takeaway

Measure point and range access, scan cost, compaction backlog, and recovery rather than assuming one index wins.

## Check yourself

A tombstone disappears before a lower run is compacted. What can happen? Answer: an earlier value may reappear as if deletion never occurred.

## Paired lab

Recover current state from an append log with tombstones. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/04-storage.py)
- [Rust source](../examples/rust/04-storage.rs)
