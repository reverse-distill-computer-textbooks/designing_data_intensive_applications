# 4. Storage and Retrieval

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch04.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After working through this note you should be able to:

- Explain how a log-structured store (hash-indexed log, SSTable, LSM-tree) and a page-oriented store (B-tree) turn writes and reads into disk operations, including crash recovery with a write-ahead log.
- Compute a Bloom filter's false-positive rate, its optimal number of hash functions and the bits per key a target rate needs; compute B-tree depth from page size, row size and fan-out.
- Compare LSM-trees and B-trees by write amplification, read amplification, space amplification and latency predictability, and pick one for a stated workload.
- Choose between primary, secondary, compound, clustered and covering indexes for a given query, and say what an in-memory database does about durability.
- Explain why analytical (OLAP) storage is column-oriented, and work bitmap and run-length encoding, sort orders, vectorized execution, materialized views and data cubes by hand.
- Build a toy inverted index with phrase search, and explain how vector embeddings are searched with approximate nearest-neighbour indexes (IVF, HNSW) and how recall is measured.

## Transactional indexes

Online transaction processing (OLTP) means many small requests, each touching a handful of records found by key: "fetch user 42", "add an item to order 9001". Three access shapes recur and cost very different amounts:

| Access | Example | Cost driver |
|---|---|---|
| Point lookup | `WHERE id = 42` | number of random page reads to reach one record |
| Range / prefix scan | `WHERE id BETWEEN 100 AND 200`, `LIKE 'abc%'` | one seek, then sequential reads; needs keys kept in sorted order |
| Full scan | `WHERE note LIKE '%late%'` | proportional to the table size |

An **index** is an additional structure derived from the primary data that speeds up some reads. Every index must be updated on every write, so indexes trade write cost and space for read speed. That is why databases do not index everything by default: the application (or DBA) chooses indexes from its query patterns.

The rest of this section builds the two big families of storage engine:

- **Log-structured** engines never modify a file in place; they append and later merge (hash-indexed logs, SSTables, LSM-trees).
- **Page-oriented / update-in-place** engines divide the disk into fixed-size pages and overwrite pages (B-trees).

### Appending and compacting

#### The simplest store: an append-only log with a hash index

Store every write as a record appended to the end of a file. Appending is sequential I/O, which is fast on both disks and SSDs, and the file is never partly overwritten, so a crash can at worst leave a truncated last record (detectable with a checksum and discarded).

To read without scanning the whole file, keep an in-memory **hash map from key to byte offset** of that key's most recent record. A write appends the record and updates the offset; a read does one hash lookup and one seek. This is a good fit when the number of distinct keys fits in RAM but the values are large or frequently updated (for example, a counter per video URL).

Deletion appends a special record, a **tombstone**, meaning "this key is deleted". The hash map then points at the tombstone and a read returns "not found".

#### Worked example 1: a hash-indexed log in Python

```python
import os, tempfile

class HashLog:
    """Append-only log of 'key,value\n' lines with an in-memory hash index."""
    TOMBSTONE = "__deleted__"
    def __init__(self, path):
        self.path, self.index = path, {}
        open(path, "a").close()
        self._rebuild()
    def _rebuild(self):                      # crash recovery: rescan the file
        self.index.clear()
        offset = 0
        with open(self.path, "rb") as f:
            for line in f:
                key = line.split(b",", 1)[0].decode()
                self.index[key] = offset
                offset += len(line)
    def set(self, key, value):
        with open(self.path, "ab") as f:
            offset = f.tell()
            f.write(f"{key},{value}\n".encode())
        self.index[key] = offset
    def delete(self, key):
        self.set(key, self.TOMBSTONE)
    def get(self, key):
        if key not in self.index:
            return None
        with open(self.path, "rb") as f:
            f.seek(self.index[key])
            value = f.readline().decode().rstrip("\n").split(",", 1)[1]
        return None if value == self.TOMBSTONE else value
    def compact(self):                       # keep only the newest record per key
        live = {k: self.get(k) for k in self.index}
        tmp = self.path + ".compact"
        with open(tmp, "w") as f:
            for k, v in live.items():
                if v is not None:
                    f.write(f"{k},{v}\n")
        os.replace(tmp, self.path)           # atomic swap
        self._rebuild()

path = os.path.join(tempfile.mkdtemp(), "log")
db = HashLog(path)
db.set("cat", "3"); db.set("dog", "7"); db.set("cat", "4"); db.delete("dog")
print(db.index)                              # byte offsets of newest records
print(db.get("cat"), db.get("dog"), os.path.getsize(path))
db.compact()
print(db.index, os.path.getsize(path))
print(HashLog(path).get("cat"))              # survives a "restart"
```

Output:

```text
{'cat': 12, 'dog': 18}
4 None 34
{'cat': 0} 6
4
```

Check by hand: the records are `cat,3\n` (6 bytes at offset 0), `dog,7\n` (6 bytes at 6), `cat,4\n` (6 bytes at 12) and `dog,__deleted__\n` (16 bytes at 18), so the file is 6 + 6 + 6 + 16 = 34 bytes and the newest offsets are cat → 12, dog → 18. After compaction only `cat,4\n` (6 bytes) survives. Real systems (Bitcask-style stores) also write a **hint file** or snapshot of the hash map so restart does not need a full rescan.

#### Segments, compaction and merging

A single ever-growing file would eventually fill the disk. Instead the log is broken into **segments**: when the active segment reaches a size limit it is closed (becomes immutable) and writes go to a new one. A background thread performs:

- **Compaction**: rewrite a closed segment keeping only the latest record for each key.
- **Merging**: combine several compacted segments into one new segment, then switch reads to it and delete the old files.

Each segment has its own hash map; a read checks the newest segment's map first, then older ones. Because merging is only ever done on immutable files, it can run concurrently with reads and writes.

Why append-only beats overwrite-in-place: sequential writes are faster; concurrency and crash recovery are simpler (no half-overwritten value); merging old segments avoids fragmentation. Limits of the hash-index design: all keys must fit in memory, and **range queries are inefficient** (keys are in arbitrary order, so `kitty00000..kitty99999` needs one lookup per key).

**Tombstone rule.** A tombstone may be dropped only when the merge is certain that no older segment (lower level) still contains a value for that key. If the tombstone is discarded earlier, the older value becomes visible again: a deleted record is "resurrected".

#### SSTables: sorted segments

A **Sorted String Table (SSTable)** is a segment whose records are sorted by key, with each key appearing at most once per file. Sorting buys three things:

1. **Merging is a merge sort.** Read the input files side by side, repeatedly emit the smallest key; if several files contain the same key, keep the value from the newest file. This is sequential and works even when the files are far bigger than memory.
2. **A sparse index suffices.** You do not need every key in memory: keep, say, one key per 4 KiB block. To find `handiwork`, if the index holds `handbag` → offset 102400 and `handsome` → offset 106496, scan that one block.
3. **Blocks can be compressed.** Records between two sparse-index entries are grouped into a block and compressed; each index entry points at the start of a compressed block, saving space and I/O bandwidth.

#### Worked example 2: merging sorted runs, newest wins

```python
import heapq

def merge_runs(runs):
    """runs: list of sorted [(key, value)] lists, runs[0] newest. None = tombstone."""
    heap = []
    for age, run in enumerate(runs):
        for key, value in run:
            heap.append((key, age, value))
    heapq.heapify(heap)              # a real engine streams each run; same order
    out, last = [], None
    while heap:
        key, age, value = heapq.heappop(heap)
        if key == last:
            continue                 # an older version of a key we already emitted
        last = key
        out.append((key, value))
    return out

newest = [("apple", 5), ("kiwi", None)]
middle = [("banana", 2), ("kiwi", 9)]
oldest = [("apple", 1), ("cherry", 4), ("kiwi", 8)]
merged = merge_runs([newest, middle, oldest])
print(merged)
print([kv for kv in merged if kv[1] is not None])   # only if this is the LAST level
```

Output:

```text
[('apple', 5), ('banana', 2), ('cherry', 4), ('kiwi', None)]
[('apple', 5), ('banana', 2), ('cherry', 4)]
```

The heap orders by `(key, age)`, so for equal keys the newest run (age 0) pops first and older versions are skipped: `apple` takes 5, not 1. The `kiwi` tombstone beats 9 and 8. The tombstone must stay in the output unless no older data exists anywhere below; the second line is only safe when merging into the bottom level.

#### LSM-trees: memtable, flush, compaction

How do you get sorted files when writes arrive in random order? The **Log-Structured Merge-tree (LSM-tree)** design (used by LevelDB, RocksDB, Cassandra, HBase, ScyllaDB and others):

1. **Write path.** Append the write to a **write-ahead log (WAL)** on disk for durability, then insert it into an in-memory balanced tree or skip list called the **memtable**, which keeps keys sorted.
2. **Flush.** When the memtable exceeds a threshold (typically a few to tens of megabytes), freeze it, start a new memtable, and write the frozen one out as a new SSTable. Sorted order makes this a single sequential write. After the flush is durable, the corresponding WAL can be discarded.
3. **Read path.** Look in the memtable, then the frozen memtable, then SSTables from newest to oldest; the first hit (value or tombstone) is the answer.
4. **Compaction.** Background merges combine SSTables, discarding overwritten values and (eventually) tombstones.

Crash recovery: the memtable is lost on a crash, so on restart the engine replays the WAL to rebuild it. SSTables are immutable, so they are never half-updated.

#### Compaction strategies

| | Size-tiered | Leveled |
|---|---|---|
| Idea | Merge several SSTables of similar size into one bigger one (e.g. 4 × 64 MB → 256 MB) | Data lives in levels L1, L2, … each about T times larger than the last (T ≈ 10); each level is split into files with non-overlapping key ranges; a file is merged into the overlapping files of the next level |
| Write amplification | lower (each byte rewritten about once per tier) | higher (moving one byte down rewrites about T bytes of the next level) |
| Read amplification | higher: a key may be in many overlapping runs | lower: at most one file per level can contain a key |
| Space amplification | high: overwritten data lingers, and a big merge temporarily needs room for input and output | low: about 1/(1 − 1/T) ≈ 1.11 for T = 10 |
| Typical use | write-heavy ingestion | read-heavy or space-sensitive workloads |

Cassandra offers both strategies (plus time-window variants for time series); RocksDB defaults to leveled compaction, with freshly flushed L0 files allowed to overlap.

#### Bloom filters

A lookup for a key that does not exist would have to check every SSTable. A **Bloom filter** per SSTable answers "is this key possibly in this file?" with **no false negatives** and a tunable **false-positive** rate.

Structure: a bit array of m bits, all 0, and k independent hash functions h₁..hₖ mapping a key to positions 0..m−1.

- **Insert(x)**: set bits h₁(x), …, hₖ(x) to 1.
- **Query(y)**: if any of the k bits is 0, y is definitely absent (skip the file). If all are 1, y is *possibly* present (read the file).

Small illustration (m = 16, k = 3, made-up hash outputs): inserting `ant` sets bits {1, 6, 11}, `bee` sets {3, 6, 14}. The array now has 1s at {1, 3, 6, 11, 14}. Querying `cow` with hashes {3, 9, 14} finds bit 9 = 0, so `cow` is certainly absent. Querying `elk` with hashes {1, 11, 14} finds all three set although `elk` was never inserted: a false positive.

**False-positive formula (derivation).** Assume hash positions are uniform and independent. After inserting n keys, kn bits have been set (with repeats). For one particular bit:

```text
P(bit still 0) = (1 − 1/m)^(kn) ≈ e^(−kn/m)        since (1 − 1/m)^m ≈ 1/e
P(bit is 1)    ≈ 1 − e^(−kn/m)
A key not in the set is a false positive iff all k of its bits are 1:
p ≈ (1 − e^(−kn/m))^k
```

**Optimal k.** For fixed m/n, p is minimised at k = (m/n)·ln 2, where exactly half the bits are 1. Substituting gives p ≈ (1/2)^k = e^(−(m/n)(ln 2)²), so the bits per key needed for a target p is

```text
m/n = −ln p / (ln 2)² ≈ 1.44 · log₂(1/p)
p = 1%   → m/n ≈ 9.59 bits per key  (k ≈ 6.6, use 7)
p = 0.1% → m/n ≈ 14.38 bits per key (k ≈ 10)
```

#### Worked example 3: sizing a Bloom filter

A filter uses m = 1000 bits for n = 100 keys (10 bits per key).

1. Optimal k = 10 × ln 2 = 10 × 0.6931 = 6.93, so use k = 7.
2. Fraction of bits still 0: e^(−kn/m) = e^(−7·100/1000) = e^(−0.7) = 0.4966.
3. p ≈ (1 − 0.4966)^7 = 0.5034^7 = 0.00819, i.e. about 0.82%. Using the exact (1 − 1/m)^(kn) instead of the exponential gives 0.00821.
4. Check by simulation (200 filters, double hashing derived from SHA-256, 500 absent probes each): measured rate ≈ 0.009, close to the formula (the formula assumes perfectly independent hashes; the simulation also has sampling noise).
5. Compare k = 3 at the same 10 bits/key: p = (1 − e^(−0.3))³ = 0.0174, about twice as bad.

Memory check: 10 bits per key for 10⁹ keys is 10¹⁰ bits = 1.25 GB ≈ 1.16 GiB, which is why filters are kept per SSTable and loaded block by block in large stores.

### B-tree pages

The **B-tree** (in practice usually the B+ tree variant) is the standard index in relational databases and many non-relational ones. Like SSTables it keeps keys sorted, so it supports point and range queries, but its design is completely different.

#### Structure and lookup

- The database is divided into fixed-size **pages** (blocks), traditionally 4 KiB; PostgreSQL uses 8 KiB, MySQL InnoDB 16 KiB. A page is the unit of reading and writing, and pages refer to each other by page number (a pointer on disk).
- One page is the **root**. An internal page holds k sorted separator keys and k + 1 child references; the child between separators a and b covers all keys in [a, b).
- **Leaf** pages hold the keys with their values (or references to where rows live). In a B+ tree only leaves hold values, and leaves are linked left to right for range scans.
- The number of child references per page is the **branching factor** (fan-out), typically several hundred.

Lookup: start at the root, binary-search the separators, follow the child, repeat until a leaf. Cost = depth page reads. A B-tree is kept **balanced**: all leaves are at the same depth, and a tree with N keys has depth O(log N).

Update: find the leaf, change the value in the page, write the page back to the same location. References to the page remain valid because it does not move.

#### Insertion and page splits

Insert into the right leaf. If the leaf has room, done. If it overflows, **split** it into two half-full pages and insert a new separator key into the parent. If the parent overflows, split it too; a split can propagate up to the root, and a root split is the only way the tree grows taller. Deletion may **merge** or rebalance under-full pages (many engines just leave pages partly empty).

#### Worked example 4: page splits step by step

Toy rule: every page holds at most 4 keys. A leaf split keeps the lower half and *copies* the first key of the upper half into the parent (B+ tree); an internal split *moves* the middle key up. Insert 10, 20, 30, 40, 25, 35, 50, 60, 45, 55, 70, 80, 90.

```text
10,20,30,40            leaf [10 20 30 40]                     (full, no split yet)
+25                    [10 20 25 30 40] overflows → [10 20] | [25 30 40], copy 25 up
                       root [25]
+35                    leaf [25 30 35 40]
+50                    [25 30 35 40 50] → [25 30] | [35 40 50]; root [25 35]
+60, +45               [35 40 45 50 60] → [35 40] | [45 50 60]; root [25 35 45]
+55, +70               [45 50 55 60 70] → [45 50] | [55 60 70]; root [25 35 45 55]
+80, +90               [55 60 70 80 90] → [55 60] | [70 80 90]; root would be
                       [25 35 45 55 70] (5 keys) → split: move 45 up
Final:
                 [45]
        [25 35]        [55 70]
 [10 20][25 30][35 40]  [45 50][55 60][70 80 90]
```

All six leaves are at depth 3 and the keys are still in order left to right. (Checked with a small Python B+ tree that prints exactly this tree.)

#### Making B-trees reliable: WAL, latches, copy-on-write

A page split writes several pages (two children and a parent). A crash in the middle could leave an orphan page or a parent pointing at garbage. Two standard defences:

- **Write-ahead log (WAL, redo log).** Every modification is first appended to an append-only log and flushed; only then are pages changed. On restart the database replays the WAL to bring pages to a consistent state. A **torn page** (a page only partly written when power failed) is repaired from the log; some systems write full page images to the log after each checkpoint for this reason.
- **Copy-on-write (shadow paging).** Write the modified page to a new location, then new copies of its parents up to the root, then atomically switch the root pointer (LMDB works this way). Old versions stay intact, which also gives readers consistent snapshots.

Concurrency: threads updating the tree in place must not see half-split pages, so B-trees protect pages with lightweight locks (**latches**). Log-structured engines avoid most of this because they merge in the background and swap files atomically.

Optimisations worth knowing: abbreviated separator keys to raise fan-out; laying out leaves sequentially on disk (hard to maintain as the tree grows); sibling pointers between leaves; buffered/fractal-tree variants that borrow log-structured ideas.

#### Depth arithmetic

With fan-out f and L leaf pages, the number of levels is 1 + ⌈log_f L⌉ (the leaf level plus the internal levels above it). A classic back-of-envelope result: 4 levels of 4 KiB pages with fan-out 500 address 500⁴ × 4096 bytes = 2.56 × 10¹⁴ bytes = 256 TB.

#### Worked example 5: how deep is my index?

A table has 10⁹ rows of 200 bytes stored in 16 KiB B+ tree leaves filled to 70%. Internal entries are an 8-byte key plus a 6-byte child page number.

1. Rows per leaf = ⌊16384 × 0.7 / 200⌋ = ⌊57.3⌋ = 57.
2. Leaves = ⌈10⁹ / 57⌉ = 17,543,860.
3. Fan-out = ⌊16384 × 0.7 / 14⌋ = 819.
4. Level above leaves: ⌈17,543,860 / 819⌉ = 21,422 pages; next: ⌈21,422 / 819⌉ = 27; next: 1 (root).
5. Levels = leaves + 3 internal levels = **4**. Only 21,422 + 27 + 1 = 21,450 internal pages (≈ 335 MiB) exist, so they stay cached in memory and a point lookup costs about one disk read (the leaf).

### Tree versus LSM workload

Three amplification measures make the comparison precise:

- **Write amplification (WA)** = bytes written to storage ÷ bytes written by the application. It matters because disk bandwidth is finite and SSDs wear out with writes.
- **Read amplification** = storage reads per logical read (or per query).
- **Space amplification** = bytes on disk ÷ bytes of live data.

#### Worked example 6: write amplification, back of the envelope

These are simplified models, not measurements; real numbers depend on configuration and workload.

*B-tree.* Updating a 100-byte row writes the WAL record and, eventually, the whole 16 KiB page: 16384 / 100 ≈ 164 bytes written per byte of row if each update dirties a separate page (less if several updates to the same page are written together; full-page images in the WAL add more).

*Leveled LSM.* 1000 GB of data, size ratio T = 10, levels of 1, 10, 100 and 1000 GB. Each byte is written to the WAL (1), flushed (1), then pushed down three level boundaries; each push rewrites up to T bytes of the next level, so

```text
WA ≈ 1 + 1 + 10 × 3 = 32 (worst case), ≈ 1 + 1 + 5 × 3 = 17 if on average half of T is rewritten
```

*Size-tiered LSM.* 64 MB memtables, merge 4 equal runs at a time. Number of merges a byte goes through ≈ log₄(1000 GB / 64 MB) = log₄ 15625 ≈ 6.97, so about 7, giving WA ≈ 1 (WAL) + 1 (flush) + 7 = 9. Lower WA, but a point read may check one run per tier and space amplification is higher.

#### Summary of the trade-off

| Property | LSM-tree | B-tree |
|---|---|---|
| Write pattern | sequential, batched; high write throughput | random page writes in place |
| Write amplification | moderate, from repeated compaction | high for small random updates (whole pages) |
| Point read | check memtable + several levels; Bloom filters cut absent-key cost | one root-to-leaf path, predictable |
| Range read | merge iterators over several levels | walk linked leaves |
| Space | compressed, compact files (leveled); no fragmentation | pages partly empty after splits; fragmentation |
| Latency tails | compaction competes for I/O and can cause spikes; if writes outpace compaction, unmerged files pile up and reads slow down until writes are throttled | steadier |
| Keys | a key may exist in several files until compaction | each key in exactly one place, convenient for range locks in transactions |

Benchmark advice: measure with the store full and compaction running at steady state, with your real key distribution and read/write mix. A short benchmark on an empty store hides compaction debt.

### Compound and secondary keys

- A **primary key** uniquely identifies a row; the primary index maps it to the row (or the row is stored in it).
- A **secondary index** is built on another column so that `WHERE customer_id = 7` need not scan. Its values are not unique, handled either by storing a **list of matching primary keys** per index entry (like a posting list) or by making each entry unique by appending the primary key (`(customer_id, order_id)`). Both B-trees and LSM-trees can serve as secondary indexes.
- A **compound (concatenated) index** sorts by several columns in order, like a phone book sorted by (last name, first name). It serves queries on a **leftmost prefix** of the columns.

Index on `(tenant_id, created_at)`:

| Query | Uses the index well? |
|---|---|
| `tenant_id = 5` | yes, prefix |
| `tenant_id = 5 AND created_at BETWEEN t1 AND t2` | yes, one contiguous range |
| `tenant_id IN (5, 6) AND created_at > t1` | yes, two ranges |
| `created_at > t1` alone | no: matching rows are scattered across every tenant (needs a scan or a separate index) |
| `ORDER BY tenant_id, created_at` | yes, already sorted |

**Multi-dimensional indexes.** A query like `latitude BETWEEN a AND b AND longitude BETWEEN c AND d` cannot be served by one ordinary compound index, because the second column is only sorted within each value of the first. Options: map the two dimensions to one with a space-filling curve (Z-order or Hilbert) and use a normal B-tree, or use a spatial index such as an R-tree (PostGIS). The same idea applies to (red, green, blue) colour ranges or (date, temperature).

### Covering indexes

Where does the row itself live?

- **Heap file**: rows stored in no particular order; every index (primary and secondary) stores a reference to the row's location. Updating a row in place is easy if the new value fits; if it grows and must move, either all indexes are updated or a forwarding pointer is left behind.
- **Clustered index**: the row is stored inside the primary-key index's leaves (MySQL InnoDB tables are clustered on the primary key; SQL Server lets you choose one clustered index per table). Secondary indexes then store the primary key, so a secondary lookup is two index traversals.
- **Covering index (index with included columns)**: a secondary index that stores some extra columns alongside the key, so certain queries are answered from the index alone ("the index covers the query"), with no second lookup into the table. Example: index on `(customer_id)` including `(status, total)` answers `SELECT status, total FROM orders WHERE customer_id = 7` without touching the table.

Cost: duplicated column data enlarges every index entry, which increases memory/disk footprint and makes every write update more bytes; and the copies must be kept transactionally consistent (the database does this, at a price).

### In-memory state

As RAM has become cheaper, many datasets fit entirely in memory, possibly spread over several machines. Examples include Redis and Memcached (caches, where loss on restart is acceptable) and in-memory databases such as VoltDB or SAP HANA (durable).

Durability options for in-memory databases: special hardware (battery-backed RAM), appending a log of changes to disk, periodic snapshots to disk, and replicating state to other machines. On restart the state is reloaded from disk or a replica. The disk is used as an append-only log for durability, not read in normal operation.

Why are they fast? Counter-intuitively, **not mainly because they avoid reading the disk**: a disk-based engine with enough RAM caches hot pages too. The gain comes from not having to encode in-memory data structures into a disk-friendly page format. In-memory engines can also offer data models that are hard to do with disk indexes, such as Redis's priority queues and sets. A related idea ("anti-caching") lets an in-memory design evict cold records to disk and load them back on access.

Exam point: be explicit about the recovery story. "It's in memory" says nothing about what happens to an acknowledged write if the process crashes 1 ms later; you must name the log, snapshot or replica acknowledgment that preserves it.

## Analytical storage

Online analytical processing (OLAP) means few queries, each reading millions or billions of rows but only a few columns, and computing aggregates (count, sum, average). Typical example: total revenue per store per month for the last year. The cost is dominated by **bytes scanned, decoded and moved over the network**, not by B-tree depth. That changes the storage design completely.

| | OLTP | OLAP |
|---|---|---|
| Read pattern | few records by key | aggregate over many records |
| Write pattern | random, low latency, from users | bulk loads (ETL) or event streams |
| Users | end users through an application | analysts, dashboards, data scientists |
| Data | current state | history of events |
| Size | GB to TB | TB to PB |

Analytics usually runs on a separate **data warehouse** loaded from OLTP systems (ETL/ELT), so analysts do not slow down the transactional system and the data can be laid out for scans, often as a star schema (see [chapter 3](03-models.md)).

### Cloud warehouse layouts

Modern cloud warehouses (BigQuery, Snowflake, Redshift, Databricks, and open lakehouse stacks) commonly **separate storage from compute**:

- Data lives as **immutable files in object storage** (S3, GCS, Azure Blob), typically in a column-oriented file format such as Parquet or ORC, often managed by a table format such as Apache Iceberg or Delta Lake that tracks which files make up each table version (enabling snapshots, time travel and atomic commits).
- Stateless compute clusters are started and resized on demand and read those files; the same data can be queried by different engines.

Because there is no index walk, performance comes from **reading fewer bytes**:

- **Partition pruning**: if the table is partitioned by date, `WHERE day = '2026-03-01'` reads only that partition's files.
- **File-level statistics (zone maps)**: each file or row group records min/max per column; a query for `price > 1000` skips files whose max price is below 1000. Clustering or sorting data by a frequently filtered column makes these ranges narrow and skipping effective.
- **Avoiding tiny files**: each file has fixed costs (open, metadata, request latency to object storage). A streaming ingest that writes thousands of 10 KB files makes queries slow; compaction jobs rewrite them into files of hundreds of MB.

Adding more compute does not fix a query that must read every byte of a badly laid out table.

### Column-oriented layouts

In a **row-oriented** store, all values of one row are stored together. A query touching 3 of 100 columns must still read all 100 from disk. In a **column-oriented** store, all values of each column are stored together (one file or block per column). The query reads only the 3 columns it needs. Each column stores rows in the same order, so the k-th entry of every column belongs to the k-th row; a row is reassembled by taking the k-th entry from each column.

Columns compress very well because adjacent values are of the same type and often repeat.

#### Bitmap encoding and run-length encoding

If a column has few distinct values (n distinct values, many rows), store one **bitmap** per distinct value: one bit per row, 1 if the row has that value. If n is small the bitmaps are dense and stored directly; if n is large they are sparse (mostly 0) and are compressed with **run-length encoding (RLE)**: store the lengths of alternating runs of 0s and 1s. In the convention used below, the first number is always a run of 0s (possibly of length 0).

Bitmaps make filters into bitwise operations:

- `WHERE x IN (a, b)`: bitwise OR of the bitmaps for a and b.
- `WHERE x = a AND y = b`: bitwise AND of the bitmap for x = a and the bitmap for y = b (works because both columns store rows in the same order).

#### Worked example 7: bitmaps and RLE by hand

A `store_id` column for 16 rows: `3 3 7 3 9 9 9 7 3 3 3 3 7 9 3 3`.

```text
value  bitmap (row 0 → 15)   RLE (0-run, 1-run, 0-run, ...)
3      1101000011110011      0, 2, 1, 1, 4, 4, 2, 2
7      0010000100001000      2, 1, 4, 1, 4, 1, 3
9      0000111000000100      4, 3, 6, 1, 2
```

Reading the RLE for 3: zero 0s, two 1s (rows 0-1), one 0 (row 2), one 1 (row 3), four 0s (rows 4-7), four 1s (rows 8-11), two 0s (rows 12-13), two 1s (rows 14-15). The runs sum to 16 for each value, and the three bitmaps OR to all 1s with no overlaps, as they must.

Query `store_id IN (7, 9)`: OR the two bitmaps → `0010111100001100`, matching rows 2, 4, 5, 6, 7, 12, 13.

Query `store_id = 3 AND day = 2`, where the `day` column is `1` for rows 0-5 and `2` for rows 6-15, so its bitmap is `0000001111111111`: AND with the store-3 bitmap → `0000000011110011`, six rows (8, 9, 10, 11, 14, 15).

(All bitmaps and runs above were generated and checked with a short Python script.)

#### Sort order in column storage

Rows have no inherent order in a column store, but choosing one helps:

- Sort by a column that queries often filter on (often date). Then a date range is a contiguous slice, and that column becomes long runs of identical values, which RLE compresses to almost nothing. Sorting the `store_id` column above gives `3`×9, `7`×3, `9`×4: three (value, count) pairs instead of 16 values.
- A second sort key orders rows within equal first keys (e.g. `(date, product_id)`). It compresses less well because its runs are shorter; columns further down the sort order look nearly random.
- The whole row must be sorted together (you cannot sort columns independently, or you lose which values belong to the same row).
- Some systems store the same data in **several sort orders** (the C-Store/Vertica idea), since replicas are needed anyway; queries pick the best one. This differs from secondary indexes in a row store, because each copy holds the full column data rather than pointers.

#### Writing to column stores

Compressed, sorted columns make in-place updates impractical: inserting one row in the middle of a sorted table would mean rewriting every column file. The standard solution is the LSM approach:

1. New writes go into an in-memory, row-oriented (or small, unsorted) store.
2. When enough accumulate, they are sorted and merged with the column files on disk, written in bulk as new files.
3. Queries read both the on-disk columns and the recent in-memory writes and combine them; this is hidden from the user, so inserts and deletes are visible immediately.

Cloud warehouses on object storage do the same at file granularity: write new immutable files, record deletes as delete files or deletion vectors, and periodically compact.

### Compiled and vectorized execution

Once bytes are read from disk, the bottleneck becomes CPU and memory bandwidth: getting data from main memory into CPU caches, avoiding branch mispredictions, using SIMD instructions. A classic interpreted query engine (the "volcano" or iterator model) calls `next()` on each operator for each row, paying function-call and type-dispatch overhead per row. Two remedies:

- **Vectorized processing**: operators work on **batches** of values (say 1024 values of one column) at a time. A filter `price > 100` loops over a contiguous array and produces a bitmap or selection vector; an aggregate sums an array. The per-call overhead is paid once per batch; tight loops fit in the CPU cache and can use SIMD; operators can even work on compressed data directly (e.g. compare against a dictionary code or apply an operation to a whole RLE run). Examples: DuckDB, ClickHouse, Snowflake.
- **Query compilation**: generate machine code (e.g. via LLVM) specialised for the specific query, fusing the filter, projection and aggregation into a single loop over the data. Examples: HyPer/Umbra, Spark's whole-stage code generation.

Both aim at the same thing (less interpretation overhead per row) and good systems combine them. Neither helps if the query is unselective and reads far more data than necessary, or if the time is spent moving data over a network.

A tiny illustration of the vectorized style (numpy evaluates each step over the whole column array in compiled loops, rather than one Python call per row):

```python
import numpy as np
price = np.array([120, 80, 300, 95, 150])
qty   = np.array([  1,  5,   2,  4,   3])
mask = price > 100                      # one pass: selection bitmap
print(mask, (price[mask] * qty[mask]).sum())
```

Output: `[ True False  True False  True] 1170` (120×1 + 300×2 + 150×3 = 120 + 600 + 450 = 1170).

### Materialized aggregates

Many analytical queries compute the same aggregates repeatedly. A **materialized view** is a query result actually stored on disk (unlike a virtual view, which is just a saved query expanded at read time). When the underlying data changes, the materialized view must be updated (refreshed fully, or maintained incrementally). This makes writes more expensive, so materialized views are mainly used in read-heavy warehouses.

A **data cube (OLAP cube)** is a grid of aggregates grouped by several dimensions. Example: total units sold by store and product:

```text
              apples  pears | total
store A          10      5  |   15
store B           7      3  |   10
store C           0      8  |    8
-------------------------------------
total            17     16  |   33
```

Each cell is `SUM(units)` for one (store, product). The margins are aggregates over one dimension (`GROUP BY store` and `GROUP BY product`), the corner the grand total. With more dimensions (date, product, store, promotion, customer…) each margin is itself a smaller cube. Reading "total units of pears" is now a lookup instead of a scan.

Limits:

- A cube only answers queries over its dimensions and aggregates. You cannot filter on a property that is not a dimension (e.g. "sales where price > 5").
- Only **decomposable (distributive/algebraic)** aggregates roll up correctly. SUM, COUNT, MIN, MAX roll up; AVG rolls up if you store SUM and COUNT. **COUNT DISTINCT does not**: daily distinct-customer counts of 100 and 120 do not tell you how many distinct customers came across both days (anywhere from 120 to 220). Approximate sketches such as HyperLogLog can be merged and give approximate distinct counts.

So warehouses keep the raw data and use cubes or materialized views as accelerators for specific dashboards.

## Specialized search indexes

B-trees and LSM-trees index by *key order*. Some queries need a different notion of "nearby": documents containing a word, points near a location, items semantically similar to a query. Each needs its own index structure; no single ordering serves them all.

### Token retrieval

**Full-text search** finds documents containing given words. The core structure is the **inverted index**: a map from each **term** to a **posting list** of the documents that contain it (often with term frequency and positions within the document).

Building it:

1. **Tokenize** each document into terms (split on whitespace and punctuation; language-specific rules matter).
2. **Normalize**: lowercase, strip accents, optionally **stem** (`trains` → `train`) or lemmatize, drop **stop words**, add synonyms. These choices change what matches: if indexing stems words, queries must be stemmed the same way.
3. Append (doc id, positions) to each term's posting list. Posting lists are kept sorted by doc id, so AND queries are merge-intersections, and they compress well (store gaps between doc ids as varints, or as bitmaps for frequent terms).

Queries: `a AND b` intersects posting lists; `a OR b` unions them; a **phrase query** "a b" additionally requires a position p for a and p + 1 for b in the same document. **Ranking** orders matches by relevance, classically TF-IDF or BM25: a term counts more if it appears often in the document (term frequency) and is rare across the collection (inverse document frequency, idf = ln(N/df)). Fuzzy search (typos within an edit distance) is done with automata over the term dictionary (Lucene) or n-gram indexes.

Lucene (behind Elasticsearch and Solr) stores the term dictionary and posting lists in SSTable-like immutable segments that are merged in the background, the same log-structured idea as above.

#### Worked example 8: a toy inverted index with phrase search

```python
import re, math
from collections import defaultdict

docs = {
    1: "Red trains leave the north station",
    2: "The north wind is cold",
    3: "Trains from the station in the north are red and fast",
}
def tokens(text):
    return re.findall(r"[a-z0-9]+", text.lower())

index = defaultdict(dict)          # term -> {doc_id: [positions]}
for doc_id, text in docs.items():
    for pos, term in enumerate(tokens(text)):
        index[term].setdefault(doc_id, []).append(pos)

def search_all(query):             # AND query: intersect posting lists
    postings = [set(index.get(t, {})) for t in tokens(query)]
    return sorted(set.intersection(*postings)) if postings else []

def search_phrase(query):          # positions must be consecutive
    terms = tokens(query)
    hits = []
    for d in search_all(query):
        starts = index[terms[0]][d]
        if any(all(p + i in index[t][d] for i, t in enumerate(terms)) for p in starts):
            hits.append(d)
    return hits

def tfidf(query):
    N = len(docs)
    scores = defaultdict(float)
    for t in tokens(query):
        df = len(index.get(t, {}))
        if df == 0: continue
        idf = math.log(N / df)
        for d, pos in index[t].items():
            scores[d] += len(pos) * idf
    return sorted(scores.items(), key=lambda kv: -kv[1])

print(dict(index["north"]), dict(index["station"]))
print(search_all("north station"))
print(search_phrase("north station"))
print(search_phrase("station north"))
print([(d, round(s, 3)) for d, s in tfidf("red wind")])
```

Output:

```text
{1: [4], 2: [1], 3: [6]} {1: [5], 3: [3]}
[1, 3]
[1]
[]
[(2, 1.099), (1, 0.405), (3, 0.405)]
```

Check: in doc 1, `north` is token 4 and `station` token 5, adjacent, so the phrase matches; in doc 3, `station` (3) comes before `north` (6), so the AND query matches but the phrase does not. For ranking, `wind` occurs in 1 of 3 documents (idf = ln 3 = 1.099) and `red` in 2 of 3 (idf = ln 1.5 = 0.405), so doc 2 ranks first for "red wind". Note the tokenizer lowercases but does not stem, so a query for `train` would match nothing.

### Embedding retrieval

**Semantic search** finds items with similar *meaning* even if they share no words ("cancel my subscription" vs "how do I stop my plan"). An embedding model (a neural network) maps each document, image or query to a **vector embedding**, a list of numbers (often hundreds to a few thousand dimensions) such that similar items get nearby vectors. Search then means: given a query vector, find the k nearest stored vectors under a distance measure:

- **Cosine similarity** = (q · v) / (|q| |v|): the angle between vectors, ignoring length.
- **Dot product** (equals cosine if vectors are normalized to length 1).
- **Euclidean distance** |q − v|.

#### Worked example 9: the distance measure changes the answer

Query q = (1, 2, 2), |q| = 3. Candidates a = (2, 4, 4), b = (2, 1, 2), c = (−1, 0, 3).

```text
         q·v   |v|     cosine                 Euclidean |q − v|
a        18    6       18/(3·6) = 1.000       |(−1,−2,−2)| = 3.000
b         8    3        8/(3·3) = 0.889       |(−1, 1, 0)| = √2 = 1.414
c         5    √10      5/(3·3.162) = 0.527   |( 2, 2,−1)| = 3.000
```

Under cosine, a is the best match (same direction, twice as long); under Euclidean distance, b is nearest and a ties with c. Use the measure the embedding model was trained for, and normalize vectors if the model expects cosine.

#### Approximate nearest-neighbour (ANN) indexes

Exact k-nearest-neighbour search compares the query with every vector: O(N·d) per query, too slow for hundreds of millions of vectors. B-trees do not help, because in high dimensions there is no useful one-dimensional order ("curse of dimensionality"). ANN indexes trade a little accuracy for speed:

- **IVF (inverted file index)**: cluster the vectors with k-means into `nlist` clusters, each with a centroid. Each vector is stored in the posting list of its nearest centroid (an inverted index from centroid to vectors). A query finds the `nprobe` nearest centroids and scans only those lists. Larger `nprobe` → higher recall, more work. A true neighbour is missed when it sits just across a cluster boundary in a list that was not probed.
- **HNSW (hierarchical navigable small world)**: a multi-layer proximity graph. Each vector is a node linked to some of its near neighbours; upper layers contain a random, exponentially thinning subset of nodes with long-range links. Search starts at the top layer, greedily moves to the neighbour closest to the query, drops a layer when no neighbour is closer, and at the bottom layer keeps a candidate list of size `ef` (bigger `ef` → better recall, slower). Fast and accurate, but memory-hungry and slower to build.
- **Product quantization (PQ)** compresses vectors (split into sub-vectors, replace each by the id of a nearby codebook entry) so that more fit in memory; often combined with IVF.

Quality is measured by **recall@k** = |ANN top-k ∩ exact top-k| / k, reported against latency, memory and build/update cost on your own data. Deletes and updates are awkward in graph indexes (tombstones, periodic rebuilds). Vector indexes are offered by dedicated vector databases and as extensions to general-purpose ones (e.g. pgvector for PostgreSQL); filtering by metadata at the same time ("similar products under 50 euros") is a common practical difficulty.

#### Worked example 10: IVF recall versus work

A numpy experiment: 10,000 vectors in 32 dimensions drawn around 50 random centres, k-means with `nlist` = 100, 100 noisy queries, exact top-10 as ground truth.

```text
nprobe= 1 recall@10=0.817 vectors scanned=142 of 10000
nprobe= 2 recall@10=0.957 vectors scanned=214 of 10000
nprobe= 5 recall@10=1.000 vectors scanned=507 of 10000
nprobe=10 recall@10=1.000 vectors scanned=1042 of 10000
```

Probing 5 of 100 lists scanned about 5% of the vectors and found every true neighbour on this (strongly clustered) data; with one list, about 18% of true neighbours were in unprobed neighbouring clusters. Real embeddings are less cleanly clustered, so you would typically need a larger `nprobe` for the same recall. The point is the shape of the trade-off, which you must measure on your corpus.

## Common mistakes / exam traps

- **"LSM-trees are faster than B-trees" (or vice versa).** Neither is universally faster. LSMs usually win on write throughput and compression; B-trees on read predictability. State the workload and the amplification you care about.
- **Dropping a tombstone too early.** A tombstone can be discarded only when no older run anywhere below could still hold the key; otherwise deleted data reappears.
- **Thinking a Bloom filter can give false negatives.** It cannot (a plain Bloom filter does not support deleting keys, which is what would cause them). It gives false positives; the cost of a false positive is one unnecessary file read.
- **Bloom filter formula slips:** p = (1 − e^(−kn/m))^k, not (e^(−kn/m))^k; optimal k = (m/n) ln 2, not (n/m) ln 2. More hash functions is not always better: beyond the optimum, p rises again.
- **Forgetting the WAL makes writes durable in both families.** An LSM memtable and B-tree dirty pages are both protected by a WAL; without it a crash loses acknowledged writes.
- **Compound index order.** An index on (a, b) does not serve a filter on b alone. A range on a followed by a filter on b only narrows by a.
- **Confusing clustered and covering.** Clustered: the table rows live in the index. Covering: a secondary index holds enough columns to answer a query alone.
- **"In-memory databases are fast because they skip disk reads."** The bigger win is avoiding the overhead of encoding data structures for disk; durability still needs a log, snapshot or replica.
- **Column store misconceptions.** You cannot sort each column independently; all columns must share one row order. Column stores are poor at single-row lookups and frequent in-place updates.
- **RLE bookkeeping.** Fix a convention (here: start with a 0-run, possibly of length 0) and check that the runs sum to the number of rows.
- **Cubes and distinct counts.** COUNT DISTINCT and medians do not roll up from pre-aggregated cells.
- **ANN results are approximate.** Report recall against exact search; a vector index that returns k results is not guaranteed to return the true k nearest.
- **Cosine vs Euclidean.** They can rank the same candidates differently unless vectors are normalized.

## Takeaway

Measure point and range access, scan cost, compaction backlog, and recovery rather than assuming one index wins.

### Cheat sheet

```text
Hash-indexed log      append records; RAM hash map key → offset; segments + compaction/merge;
                      keys must fit in RAM; no efficient range queries
SSTable               sorted segment, one entry per key; merge = merge sort (newest wins);
                      sparse index + compressed blocks
LSM-tree              WAL + memtable (sorted, in RAM) → flush to SSTable → background compaction
                      read: memtable → newest SSTable → … ; tombstones kept until bottom level
Size-tiered           merge similar-size runs: lower write amp, higher read & space amp
Leveled               levels ×T, non-overlapping files per level: higher write amp, lower read/space amp
Bloom filter          p ≈ (1 − e^(−kn/m))^k ; k_opt = (m/n) ln 2 ; m/n = −ln p/(ln 2)² ≈ 1.44 log₂(1/p)
                      10 bits/key, k = 7 → p ≈ 0.82 % ; no false negatives
B-tree                fixed pages (4–16 KiB), fan-out f in the hundreds, balanced, depth O(log_f N)
                      levels = 1 + ⌈log_f(leaf pages)⌉ ; 500⁴ × 4 KiB = 256 TB with 4 levels
                      insert overflow → split, separator to parent; root split grows height
                      crash safety: WAL (redo log) or copy-on-write; latches for concurrency
Amplification         write amp = disk bytes written / app bytes written; also read and space amp
Indexes               secondary (non-unique: list of PKs or key+PK); compound (leftmost prefix);
                      multidimensional (space-filling curve, R-tree); heap file vs clustered;
                      covering = included columns, no table lookup
In-memory DB          durability via log/snapshot/replica/battery RAM; speed from no disk encoding
OLAP storage          column-oriented; read only needed columns; compression
Bitmaps / RLE         bitmap per distinct value; IN = OR, AND across columns = AND; RLE runs of 0/1
Sort order            first sort key → long runs → great RLE; one shared row order for all columns
Column writes         in-memory write store + bulk merge (LSM idea); immutable files + compaction
Execution             vectorized (batches of column values, SIMD) / compiled (fused generated code)
Materialized view     stored query result, refreshed on change; data cube = grid of aggregates;
                      SUM/COUNT/MIN/MAX roll up, COUNT DISTINCT does not
Inverted index        term → posting list (doc ids, positions); AND = intersect; phrase = adjacent
                      positions; ranking TF-IDF/BM25, idf = ln(N/df)
Vector search         embeddings; cosine / dot / Euclidean; ANN: IVF (nlist, nprobe), HNSW (layers, ef),
                      PQ compression; quality = recall@k vs latency/memory
```

## Check yourself

**1.** A tombstone disappears before a lower run is compacted. What can happen?

**Solution.** An earlier value may reappear as if deletion never occurred. Reads go newest to oldest; with the tombstone gone, the first record found for the key is the old value still sitting in the lower run. That is why tombstones are kept until compaction reaches the oldest level that could contain the key.

**2.** An SSTable holds 2 million keys and you can spend 2.5 MB on its Bloom filter. Choose k, compute the false-positive rate, and estimate how many unnecessary disk reads 50,000 lookups of absent keys cause.

**Solution.** m/n = 2,500,000 × 8 bits / 2,000,000 keys = 10 bits per key. Optimal k = 10 × ln 2 = 6.93 → k = 7. p = (1 − e^(−7/10))^7 = (1 − 0.4966)^7 = 0.5034^7 ≈ 0.0082. Expected false positives = 50,000 × 0.0082 ≈ 410 unnecessary reads, instead of 50,000 without a filter.

**3.** A B+ tree uses 8 KiB pages packed full. Rows are 160 bytes; internal entries are 16 bytes (8-byte key, 8-byte pointer). How many levels does a 500-million-row table need, and why does a point lookup typically cost only one disk read?

**Solution.** Rows per leaf = ⌊8192/160⌋ = 51. Leaves = ⌈500,000,000/51⌉ = 9,803,922. Fan-out = 8192/16 = 512. Internal levels: ⌈9,803,922/512⌉ = 19,149; ⌈19,149/512⌉ = 38; ⌈38/512⌉ = 1. So 3 internal levels + the leaf level = 4 levels. The internal pages number 19,149 + 38 + 1 = 19,188, about 19,188 × 8 KiB ≈ 150 MiB, small enough to stay in the buffer cache, so only the leaf read goes to disk.

**4.** Insert 50 into this B+ tree with at most 4 keys per page: root [30]; leaves [10 20] and [30 35 40 45]. Show the result.

**Solution.** 50 belongs in the right leaf (50 ≥ 30): [30 35 40 45 50] has 5 keys, so split it into [30 35] and [40 45 50] and copy the first key of the new right page, 40, into the parent. The root becomes [30 40] with three leaves [10 20], [30 35], [40 45 50]. The root has 2 keys (≤ 4), so no further split; depth is unchanged.

**5.** You run a metrics service ingesting 200,000 small writes per second, mostly appended by time, read occasionally by time range, with tight disk space. A colleague proposes a B-tree on a random UUID key. Critique the design and propose an alternative.

**Solution.** Random UUID keys scatter inserts across all leaves: each small write dirties a different page (high write amplification, roughly page size ÷ row size), causes splits everywhere, and leaves pages half full (wasted space). Range reads by time would also need a separate index. Better: an LSM-tree keyed by (series id, timestamp): writes are batched sequentially through the memtable, SSTables are compressed, and a time range for one series is a contiguous key range. With space tight, prefer leveled compaction (space amplification about 1.1) over size-tiered, accepting higher write amplification, or a time-window strategy if old data is never updated. Either way, benchmark at steady state with compaction running.

**6.** A table has an index on `(country, city, signup_date)`. For each query say whether the index can be used as a single contiguous range scan: (a) `country = 'NL' AND city = 'Delft'`; (b) `city = 'Delft'`; (c) `country = 'NL' AND signup_date > '2026-01-01'`; (d) `country = 'NL' AND city = 'Delft' AND signup_date > '2026-01-01'`.

**Solution.** (a) Yes, leftmost two columns: one range. (b) No: city is not a leftmost prefix; Delft rows are spread across all countries. (c) Partly: the index narrows to all NL entries (one range), but signup_date is sorted only within each city, so the date condition must be checked on every NL entry rather than bounding the scan. (d) Yes: equality on the first two columns and a range on the third is one contiguous range.

**7.** A column has RLE-encoded bitmaps (convention: first run is 0s) for 12 rows: value `A`: 0, 3, 5, 4; value `B`: 3, 5, 4. Decode both, check consistency, and compute `WHERE v = 'A' AND w = 'yes'` where the `w = 'yes'` bitmap is `101010101010`.

**Solution.** A: zero 0s, three 1s, five 0s, four 1s → `111000001111` (3 + 5 + 4 = 12 ✓). B: three 0s, five 1s, four 0s → `000111110000` ✓. A OR B = all 1s and A AND B = all 0s, so they partition the rows consistently. A AND w: `111000001111` AND `101010101010` = `101000001010`, rows 0, 2, 8, 10: four rows.

**8.** Daily summary tables store, per day, `SUM(amount)`, `COUNT(*)`, `AVG(amount)` and `COUNT(DISTINCT customer)`. Which of these can be combined to give exact values for a whole week, and how?

**Solution.** Weekly SUM = sum of daily sums. Weekly COUNT = sum of daily counts. Weekly AVG = (sum of daily sums) / (sum of daily counts); averaging the seven daily averages is wrong unless every day has the same count. Weekly COUNT DISTINCT cannot be derived: a customer who bought on several days would be counted several times, so the exact value lies between the largest daily value and the sum. Store raw data, or a mergeable sketch (e.g. HyperLogLog) for an approximation.

**9.** Using the documents of worked example 8, add doc 4: "North station trains". What do `search_all("north station")`, `search_phrase("north station")` and the idf of `north` become?

**Solution.** Doc 4 tokens: north(0), station(1), trains(2). `north` now appears in docs 1, 2, 3, 4 and `station` in 1, 3, 4, so the AND query returns [1, 3, 4]. Phrase: doc 1 (4, 5) ✓, doc 3 (station 3 before north 6) ✗, doc 4 (0, 1) ✓ → [1, 4]. idf(north) = ln(N/df) = ln(4/4) = 0: a term in every document carries no ranking weight.

**10.** An IVF index has `nlist` = 1,000 lists over 50 million vectors and is queried with `nprobe` = 8. Roughly how many distance computations does a query do, and what happens to recall and latency if you raise `nprobe` to 32?

**Solution.** Compare against 1,000 centroids, then scan 8 lists of about 50,000,000/1,000 = 50,000 vectors: 1,000 + 400,000 ≈ 401,000 distance computations, versus 50 million for exact search (about 125 times fewer). With `nprobe` = 32: 1,000 + 1,600,000 ≈ 1.6 million computations, about 4 times the scanning work; recall rises (fewer true neighbours sit in unprobed lists) but with diminishing returns. Measure recall@k against exact search on a sample of queries to pick the value.

## Paired lab

Recover current state from an append log with tombstones. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/04-storage.py)
- [Rust source](../examples/rust/04-storage.rs)
