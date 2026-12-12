# 11. Batch Processing

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch11.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After this chapter you should be able to:

- Define a batch job (bounded input, derived output, judged by throughput) and explain why immutable inputs make reruns safe.
- Write a log-analysis query as a Unix pipeline and as a program; contrast in-memory hashing with external sorting.
- Describe distributed filesystems, object stores, schedulers and workflow orchestrators.
- Trace MapReduce (map, partition, sort, shuffle, reduce, combiner) by hand and explain how dataflow engines generalize it.
- Implement and choose sort-merge, broadcast hash and partitioned hash joins; handle skew.
- Explain fault tolerance by recomputation and safe publication of outputs for analytics, ML features and serving.

*Online services* answer one request at a time and are judged by response time. *Batch jobs* read a large bounded input, run for minutes or hours, write an output, and are judged by throughput and total job time. *Stream processors* (Chapter 12) also derive output with nobody waiting, but their input never ends; partitioning, shuffles, joins and recomputation carry straight over.

## Local pipelines
Batch jobs operate on finite inputs. Keep original inputs immutable until downstream output is verified.

The most important property of a well-built batch job is that it behaves like a pure function of its input: `output = f(input, code version)`. If the input files are never modified and the job writes to a fresh location, a bug can be fixed by deploying new code and rerunning, and a half-finished run can simply be thrown away. This tolerance of *human* mistakes is why the pattern scales from a laptop pipeline to a thousand-node cluster.

### Log query

Parse records, filter successful requests, and aggregate by route. Treat malformed input explicitly and report skipped records; silently ignoring them biases results.

A web server access log in the common "combined" format has one request per line. Split on whitespace and the fields are: `$1` client IP, `$4`–`$5` timestamp, `$6` method, `$7` path, `$8` protocol, `$9` status, `$10` bytes, then referrer and user agent.

#### Worked example 1: top routes with a Unix pipeline

Sample input (`access.log`, 11 lines, one deliberately malformed):

```text
10.0.0.5 - - [03/Mar/2026:09:00:01 +0000] "GET /home HTTP/1.1" 200 5120 "-" "Mozilla/5.0"
10.0.0.7 - - [03/Mar/2026:09:00:02 +0000] "GET /search?q=tea HTTP/1.1" 200 812 "-" "curl/8.0"
10.0.0.5 - - [03/Mar/2026:09:00:04 +0000] "GET /cart HTTP/1.1" 200 640 "-" "Mozilla/5.0"
10.0.0.9 - - [03/Mar/2026:09:00:04 +0000] "GET /home HTTP/1.1" 200 5120 "-" "Mozilla/5.0"
10.0.0.7 - - [03/Mar/2026:09:00:05 +0000] "GET /missing HTTP/1.1" 404 120 "-" "curl/8.0"
10.0.0.5 - - [03/Mar/2026:09:00:07 +0000] "POST /cart HTTP/1.1" 200 64 "-" "Mozilla/5.0"
10.0.0.3 - - [03/Mar/2026:09:00:08 +0000] "GET /home HTTP/1.1" 200 5120 "-" "Mozilla/5.0"
garbage line without fields
10.0.0.9 - - [03/Mar/2026:09:00:09 +0000] "GET /cart HTTP/1.1" 500 0 "-" "Mozilla/5.0"
10.0.0.3 - - [03/Mar/2026:09:00:11 +0000] "GET /search?q=mugs HTTP/1.1" 200 790 "-" "Mozilla/5.0"
10.0.0.8 - - [03/Mar/2026:09:00:12 +0000] "GET /home HTTP/1.1" 200 5120 "-" "Mozilla/5.0"
```

The naive "most requested paths" pipeline:

```sh
awk '{print $7}' access.log | sort | uniq -c | sort -rn | head -3
```

`awk` prints field 7; `sort` makes identical paths adjacent; `uniq -c` collapses each run of *adjacent* duplicates into `count line`; `sort -rn` orders by count descending; `head -3` keeps three. Output:

```text
      4 /home
      3 /cart
      1 /search?q=tea
```

Two bugs: the 404 and 500 are counted (inflating `/cart`), and `/search?q=tea` and `/search?q=mugs` count as different routes. Fixed, with deterministic tie-breaking (count descending, then path):

```sh
awk '$9 == 200 {split($7, p, "?"); print p[1]}' access.log \
  | sort | uniq -c | sort -k1,1nr -k2,2
```

```text
      4 /home
      2 /cart
      2 /search
```

Check: 11 lines minus the 404, the 500 and the garbage line leave 8 status-200 lines = 4 + 2 (GET and POST /cart) + 2. The garbage line vanished silently (empty `$9`); a careful job counts it:

```sh
awk 'NF < 10 {bad++; next} $9 == 200 {n++} END {print "skipped", bad, "ok200", n}' access.log
# skipped 1 ok200 8
```

### Small tools or custom code

Pipes compose operators and apply backpressure. A single program can track typed errors and share parsing logic when shell quoting and intermediate formats become fragile.

The Unix philosophy: (1) each program does one thing well; (2) all programs share a *uniform interface* (a byte stream of newline-separated records), so any output can feed any input; (3) the shell does the wiring, separating logic from composition; (4) inputs stay immutable, so you can rerun, peek at intermediate output with `head`, or save it and resume. A pipe's bounded buffer blocks a fast writer behind a slow reader: *backpressure* for free. Weaknesses: the interface is untyped (a space inside a field shifts `$7`), errors are easily lost, and it runs on one machine. The same query as a program:

```python
import sys
from collections import Counter

def top_routes(lines, k=3):
    counts, skipped = Counter(), 0
    for line in lines:
        f = line.split()
        if len(f) < 10 or not f[8].isdigit():
            skipped += 1                 # malformed: count it, don't hide it
            continue
        if f[8] == "200":
            counts[f[6].split("?")[0]] += 1
    ranked = sorted(counts.items(), key=lambda kv: (-kv[1], kv[0]))
    return ranked[:k], skipped

with open(sys.argv[1]) as fh:
    top, skipped = top_routes(fh)
print(top, "skipped:", skipped)
```

Output: `[('/home', 4), ('/cart', 2), ('/search', 2)] skipped: 1`, matching the pipeline. Distributed engines aim to keep the pipeline's virtues, add the program's (typed records, error accounting), and scale out.

### Sorting or hashing

A hash table counts unique keys in memory, using O(cardinality) space. An external sort streams sorted runs with bounded memory and groups equal adjacent keys.

The Python version keeps one `Counter` entry per distinct route: O(k) memory for k distinct keys, whatever the number of lines. Fine for a few thousand routes; fatal for one entry per user or IP on a large site.

`sort | uniq -c` holds one group at a time once sorted, and GNU `sort` spills to disk. *External merge sort*: sort memory-sized chunks and write each as a sorted *run*, then k-way merge the runs (a min-heap of run heads). With memory M and data N there are about N/M runs: 100 GB with a 1 GB buffer gives 100 runs and one 100-way merge pass, so each byte is read twice and written twice. Sorting streams sequentially through disk, which is why it underlies the MapReduce shuffle and LSM-tree compaction (Chapter 4).

Rule of thumb: hash when the set of distinct keys fits in memory; sort (or partition, then hash each partition) when it does not.

## Distributed jobs

Parallel workers need durable input, task assignment, and a commitment rule for outputs.

Scaling out needs shared storage (a distributed filesystem or object store), a scheduler that places tasks, and an orchestrator that runs pipelines in dependency order, all tolerant of machines failing mid-job.

### Distributed filesystems

Large blocks spread bytes across machines and may enable data-local scheduling. Keep metadata and block-recovery assumptions explicit.

HDFS (modelled on the Google File System) splits files into large blocks (typically 128 MB) and stores each on several machines: usually three replicas, or an erasure code such as Reed–Solomon, which survives lost fragments with less storage overhead. A metadata server (the *NameNode*) maps files to blocks and blocks to machines; a *DataNode* on each machine serves bytes. Consequences:

- Files are written once, then appended to or replaced, never edited in place: a natural fit for immutable input.
- The NameNode is made highly available with a standby and a replicated edit log (Chapter 10); its memory caps the file count, so millions of tiny files are an anti-pattern.
- Storage and compute share machines, so the scheduler can run a task where a replica of its block lives (*data locality*) and read from local disk.
- When a disk or node dies, its blocks are re-replicated from surviving copies.

Arithmetic: 100 machines × 10 disks × 200 MB/s = 200 GB/s aggregate, so scanning 10 TB takes 10×10¹² / (1000 × 200×10⁶) = 50 s. Many disks in parallel is what makes batch fast.

### Object stores

Disaggregated storage decouples compute lifespan from data retention. Use immutable object names plus explicit manifests instead of assuming directory rename is atomic.

Object stores (Amazon S3, Google Cloud Storage, Azure Blob Storage and compatibles) hold immutable objects under keys in a flat per-bucket namespace. What matters for batch:

- **No real directories.** `logs/2026-03-03/part-0001.parquet` is just a key; listing is a prefix scan; "renaming a directory" copies and deletes every object, neither fast nor atomic. So the Hadoop-era commit (write to `_temporary/`, rename into place) is unsafe here.
- **Whole-object writes**, no appends or in-place edits.
- **Disaggregation.** Compute clusters can be created per job and destroyed while data stays. Locality is gone; you rely on network bandwidth and columnar formats (Parquet, ORC) that fetch only the needed columns and row groups.

Robust commit: write objects under unique names, then publish a small *manifest* (the file list of this table version) with one atomic write or compare-and-swap. Open table formats (Apache Iceberg, Delta Lake, Apache Hudi) formalize this: a table is a sequence of manifest snapshots, giving readers snapshot isolation and "time travel".

### Orchestration

Represent job dependencies as a DAG. Retry failed tasks from durable inputs and publish output only after all required partitions finish.

Two layers are often confused:

- **Resource manager / scheduler** (YARN, Kubernetes, cloud batch services) owns CPUs, memory and GPUs and decides which task runs where: bin-packing, fairness and quotas between teams, priorities and *preemption* (killing low-priority tasks, acceptable because batch tasks can be retried), data locality, and *gang scheduling* (all N workers start together or none).
- **Workflow orchestrator** (Airflow, Dagster, Prefect, Argo) knows job C consumes the outputs of A and B, runs jobs in topological order of the DAG, triggers on schedules or new input partitions, retries, and *backfills* past dates.

Within a job, a driver (MapReduce's application master, Spark's driver) requests containers, tracks tasks and reschedules those whose machine failed. Output is committed only when every task succeeds.

## Execution models

A map phase transforms independent records; a reduce phase combines groups.

### MapReduce

Map emits key-value pairs; shuffle groups by key; reduce produces results per group. Combiners are safe only when partial aggregation preserves the result.

MapReduce, as popularized by Google and Hadoop, asks the programmer for two functions:

```text
map(input_record)          -> zero or more (key, value) pairs
reduce(key, [values...])   -> zero or more output records
```

The framework does everything else:

1. **Split** the input (often one split per block); one *map task* per split calls `map` on each record.
2. **Partition** each output pair to reducer `hash(key) mod R`, so a key's values meet in one place.
3. **Sort and spill**: each map task sorts its output by key within each partition onto local disk, giving M × R segments (2000 maps × 500 reducers = 1,000,000).
4. **Shuffle**: each reducer fetches its partition from every map task and merges the sorted segments (external-sort merge).
5. **Reduce**: walk keys in sorted order, call `reduce` once per key, write one output file per reducer (`part-00000`, ...).

A **combiner** applies reduce-like logic to each map task's output before the shuffle. It is correct only for *associative, commutative* operations whose partial results can be fed back in: sum, count, min, max; mean only via (sum, count); never median. It may run zero, one or many times.

#### Worked example 2: word count with partitioning and a combiner

Three splits, two reducers, and CRC32 as the partition hash (Python's built-in `hash()` of strings is randomized per process, so it cannot serve as a stable partitioner):

```python
import zlib
from collections import defaultdict

splits = ["the cat sat on the mat", "the dog sat", "a cat and a dog"]
R = 2
part = lambda key: zlib.crc32(key.encode()) % R

def mapper(line):
    for w in line.split():
        yield w, 1

def run(use_combiner):
    map_out = []
    for s in splits:                                    # one map task per split
        buckets = [defaultdict(list) for _ in range(R)]
        for k, v in mapper(s):
            buckets[part(k)][k].append(v)
        if use_combiner:                                # local partial sums
            buckets = [{k: [sum(vs)] for k, vs in b.items()} for b in buckets]
        map_out.append(buckets)
    shuffled = sum(len(vs) for b in map_out for p in b for vs in p.values())
    result = {}
    for r in range(R):                                  # reducer r pulls partition r
        grouped = defaultdict(list)
        for buckets in map_out:
            for k, vs in buckets[r].items():
                grouped[k].extend(vs)
        for k in sorted(grouped):                       # keys arrive sorted
            result[k] = (r, sum(grouped[k]))
    return result, shuffled

res, n0 = run(False)
res2, n1 = run(True)
assert {k: v for k, (_, v) in res.items()} == {k: v for k, (_, v) in res2.items()}
for k in sorted(res):
    print(k, "-> reducer", res[k][0], "count", res[k][1])
print("pairs shuffled without combiner:", n0, " with combiner:", n1)
```

Output:

```text
a -> reducer 1 count 2
and -> reducer 1 count 1
cat -> reducer 0 count 2
dog -> reducer 1 count 2
mat -> reducer 0 count 1
on -> reducer 0 count 1
sat -> reducer 0 count 2
the -> reducer 0 count 3
pairs shuffled without combiner: 14  with combiner: 12
```

Check: 6 + 3 + 5 = 14 words, so 14 pairs without a combiner; the combiner merges the two `("the", 1)` in split 1 and the two `("a", 1)` in split 3, saving 2. Counts sum to 14. On real text, common words repeat in every split and the combiner saves far more.

#### Fault tolerance in MapReduce

A failed map task is rerun elsewhere from its replicated input split; a failed reduce task refetches its partition from the map outputs. Each attempt writes to a temporary location and only one attempt's output is committed. This works because tasks are **deterministic** and side-effect free. Reading the clock, unseeded randomness or writing to an external database breaks it: a retry gives different output or repeats the side effect.

Why retry tasks, not jobs? If each of 10,000 tasks fails independently with probability 0.001, P(at least one failure) = 1 − 0.999¹⁰⁰⁰⁰ ≈ 0.99995, yet the expected number of failures is only 10: rerunning 10 tasks is cheap, restarting the job would almost never finish. Likewise *stragglers*: if each of 1000 tasks has a 1 % chance of running 10× slower, P(at least one) = 1 − 0.99¹⁰⁰⁰ ≈ 0.99996, and the job waits for its slowest task. *Speculative execution* runs a duplicate of a slow task and keeps the first to finish (again, safe only if deterministic).

### Dataflow engines

Fused stages avoid some intermediate writes; lineage can recover lost intermediate work but may increase replay cost.

Chained MapReduce jobs write every intermediate result to the replicated filesystem, wait for each stage to finish completely, and sort whether or not anything needs sorting. Dataflow engines (Spark, Flink in batch mode, Tez, warehouse engines) run the whole workflow as one DAG of general *operators* (map, filter, join, groupBy, aggregate, sort, window):

- Operators needing no repartitioning (map → filter → map) are *fused* into one stage and pipelined, with no intermediate files.
- Data is shuffled only where the key changes, and sorted only if an operator needs it (hash aggregation does not).
- Intermediates stay in memory or on local disk, not replicated storage.
- Seeing the whole plan, the engine can choose join algorithms and task placement.

**Fault tolerance by recomputation.** A lost intermediate partition is rebuilt from its *lineage* (the input and operators that produced it; Spark's RDD model), recomputing only lost partitions from the nearest surviving ancestor. Caveats: (1) operators must be deterministic, or a recomputed partition may differ from what downstream tasks already consumed, forcing them to rerun too; (2) behind a wide (shuffle) dependency, one lost partition can require many upstream partitions. Long lineages are cut by *checkpointing* an intermediate dataset to durable storage.

### Network exchange

Repartitioning sends rows to remote workers; local combine can shrink bytes shuffled. One skewed partition can dominate completion time.

A **shuffle** (exchange) sends each record to the worker owning its new key: all-to-all, each of M upstream tasks sending a slice to each of R downstream tasks. It crosses the network, often spills on both sides, and is a barrier (a downstream task needs data from *every* upstream task), so it usually dominates cost. Shrink it by filtering and projecting early, combining locally (an 80 % combiner reduction turns 40 GB of map output into 8 GB shuffled), or avoiding it when inputs are already partitioned by the key. A *narrow* dependency (map, filter) means each output partition needs one input partition: no shuffle, cheap recovery. A *wide* one (groupBy, join on a new key) needs many: shuffle, costly recovery.

### Joining and grouping

Broadcast a genuinely small dimension table; shuffle both large tables by join key when necessary. A hot join key may need skew-specific handling.

A batch join matches *all* records of one dataset with *all* matching records of another (every page view with its user's profile). Querying a remote database per record would be slow, overload it, and make the job non-deterministic, so jobs join against a snapshot copy in the same storage. GROUP BY uses the same machinery: bring equal keys to one place.

#### Worked example 3: three join algorithms

```python
import zlib
from collections import defaultdict

views = [(7, "/home"), (3, "/cart"), (7, "/cart"), (9, "/home"),
         (3, "/home"), (4, "/search"), (7, "/home")]           # large fact table
users = [(3, "1990"), (7, "2001"), (9, "1985"), (5, "1979")]   # small dimension

def sort_merge_join(left, right):
    """Reduce-side join: sort both inputs by key, then merge."""
    L, Rr = sorted(left), sorted(right)
    i = j = 0; out = []
    while i < len(L) and j < len(Rr):
        if L[i][0] < Rr[j][0]:   i += 1
        elif L[i][0] > Rr[j][0]: j += 1
        else:
            k, i2, j2 = L[i][0], i, j
            while i2 < len(L) and L[i2][0] == k:   i2 += 1
            while j2 < len(Rr) and Rr[j2][0] == k: j2 += 1
            out += [(k, a[1], b[1]) for a in L[i:i2] for b in Rr[j:j2]]
            i, j = i2, j2
    return out

def broadcast_hash_join(big, small):
    """Map-side join: each task loads the whole small table into a hash map."""
    table = dict(small)
    return [(k, v, table[k]) for k, v in big if k in table]

def partitioned_hash_join(big, small, P=2):
    """Both sides partitioned identically; join partition i with partition i."""
    p = lambda k: zlib.crc32(str(k).encode()) % P
    bparts, sparts = defaultdict(list), defaultdict(dict)
    for k, v in big:   bparts[p(k)].append((k, v))
    for k, v in small: sparts[p(k)][k] = v
    out = []
    for i in range(P):                 # each task holds only 1/P of the small side
        t = sparts[i]
        out += [(k, v, t[k]) for k, v in bparts[i] if k in t]
    return out

a = sorted(sort_merge_join(views, users))
assert a == sorted(broadcast_hash_join(views, users)) == sorted(partitioned_hash_join(views, users))
for row in a: print(row)
```

Output (the same for all three algorithms):

```text
(3, '/cart', '1990')
(3, '/home', '1990')
(7, '/cart', '2001')
(7, '/home', '2001')
(7, '/home', '2001')
(9, '/home', '1985')
```

Check: users 3, 7, 9 have 2 + 3 + 1 = 6 views. The inner join drops user 4 (no profile) and user 5 (no views); a left outer join from `views` would keep user 4 with a null.

How each works at scale:

- **Sort-merge (reduce-side) join.** Both inputs are shuffled by key and sorted. A *secondary sort* makes the profile arrive first within each key, so the reducer streams that key's events past one profile in memory. Any sizes, but shuffles *both* sides.
- **Broadcast hash join.** If one side fits in every task's memory, copy it to every task (map-side join); the big side never moves. Do the arithmetic: 50 M users × 100 bytes = 5 GB per executor, ×200 executors = 1 TB broadcast. Not "small".
- **Partitioned hash join** (sort-based variant: *bucketed map-side merge join*). If both sides are already partitioned identically (say 64 buckets by `hash(user_id) mod 64` from earlier jobs), task i joins bucket i of each, holding 1/P of the smaller side. No shuffle, but silently wrong if partition functions or counts differ.

#### Handling skew

A **hot key** (celebrity user, null/default value, bot IP) overloads one reducer, and the job waits for it. Remedies: **detect** hot keys by sampling (Pig's skewed join, Spark adaptive query execution); **salt** the hot key with a random suffix 0..S−1 on the large side and *replicate* the other side's matching row S times; for GROUP BY, **aggregate in two stages** (by key+salt, then by key); or **broadcast** the hot keys' rows and shuffle-join the rest.

```python
import zlib, random
from collections import Counter
random.seed(1)
R = 4
events = ["celeb"] * 4000 + [f"u{random.randrange(3000)}" for _ in range(6000)]
p = lambda k: zlib.crc32(k.encode()) % R

plain = Counter(p(k) for k in events)
print("plain:", [plain[i] for i in range(R)])

HOT, S = {"celeb"}, 8                      # S = number of salt values
salted = lambda k: f"{k}#{random.randrange(S)}" if k in HOT else k
salt = Counter(p(salted(k)) for k in events)
print("salted:", [salt[i] for i in range(R)])
```

Output: `plain: [1470, 1509, 1530, 5491]` (max/mean = 5491/2500 = 2.20) and `salted: [2434, 2538, 2536, 2492]` (max/mean = 1.02). With S = 4 the four salted keys happened to hash onto only two reducers: salted keys still go through the hash, so use more salts than reducers or route them explicitly.

### Declarative queries

SQL gives an optimizer freedom to reorder operators where semantics permit. Verify actual plans rather than treating written query order as execution order.

Hand-written MapReduce fixes join algorithm and operator order in code. Declarative languages (Hive, Spark SQL, Trino/Presto, BigQuery, Snowflake; earlier Pig) state *what*, and the optimizer chooses *how*: pushing filters and projections into the scan (using Parquet column statistics), reordering joins, choosing broadcast vs shuffle from statistics, fusing operators, executing vectorized over columnar batches (Chapter 4). Batch engines gained SQL and cost-based optimizers; warehouses gained arbitrary code (UDFs, Python). Check `EXPLAIN`: a filter written after a join may run before it.

### DataFrames

A DataFrame pipeline can be lazy and optimized as a plan, or eager in memory; know which boundary materializes data.

A DataFrame is a table manipulated by chained method calls (select, filter, join, groupBy, agg), an API from R and pandas now offered by Spark, Polars, Dask and others. **Eager** (pandas): each call runs immediately, in memory, on one machine, with no cross-step optimization. **Lazy** (Spark, Polars LazyFrame): calls build a logical plan that runs only at an *action* (`collect`, `count`, `write`), optimized like SQL. An action inside a loop, or conversion to pandas, materializes data.

#### Worked example 4: the same query as a DataFrame and as SQL

```python
import sqlite3
import pandas as pd

views = pd.DataFrame({"user_id": [7, 3, 7, 9, 3, 4, 7],
                      "path": ["/home", "/cart", "/cart", "/home", "/home", "/search", "/home"]})
users = pd.DataFrame({"user_id": [3, 7, 9, 5], "birth_year": [1990, 2001, 1985, 1979]})

out = (views.merge(users, on="user_id", how="inner")
             .query("birth_year >= 1990")
             .groupby("path", as_index=False)
             .agg(views=("user_id", "size"), users=("user_id", "nunique"))
             .sort_values("path"))
print(out.to_string(index=False))

db = sqlite3.connect(":memory:")
views.to_sql("views", db, index=False); users.to_sql("users", db, index=False)
print(db.execute("""SELECT path, COUNT(*), COUNT(DISTINCT v.user_id)
                    FROM views v JOIN users u ON v.user_id = u.user_id
                    WHERE u.birth_year >= 1990 GROUP BY path ORDER BY path""").fetchall())
```

Output:

```text
 path  views  users
/cart      2      2
/home      3      2
[('/cart', 2, 2), ('/home', 3, 2)]
```

Check: users born from 1990 are 3 and 7; /cart was viewed by 3 and 7 (2, 2), /home by 7, 3, 7 (3 views, 2 users). pandas joined *before* filtering; a lazy engine would push the filter below the join.

## Where batch fits

Use batch when bounded recomputation is simpler and meets freshness requirements.

### ETL

Extract stable inputs, transform with reproducible code, and load into a versioned target. Quarantine invalid rows with auditable reasons.

ETL jobs copy data from operational databases (via snapshots or CDC, Chapter 12) into a warehouse or lake, cleaning, deduplicating and reshaping it (for example into a star schema, Chapter 3); ELT loads raw data first and transforms with SQL inside the warehouse. Keep the raw extract immutable, key each transformation by input partition (a date) so it can rerun, and quarantine invalid rows with a reason.

### Analytics

A partitioned daily metric can be reprocessed cheaply if late events are assigned to the correct date and results overwrite rather than double-append.

Analytics jobs run scheduled SQL over columnar files. Make runs **idempotent**: compute partition `date=2026-03-03` from events whose *event time* falls that day and *overwrite* it, so a rerun after late events corrects rather than double-counts. Merge (sum, count) pairs, never averages.

### Learning pipelines

Version training datasets and feature logic; compare feature generation against serving to detect training/serving skew.

ML uses batch for *feature* tables ("purchases by this user in the last 30 days", per user per day), training sets (labels joined with features), training, batch inference, LLM data preparation (dedup, filtering, tokenization) and embeddings for vector indexes (Chapter 4). Exam points:

- **Point-in-time correctness.** A 1 March example must use features as of 1 March (an as-of join), or the model trains on information unavailable at serving time (*leakage*).
- **Training/serving skew.** Separate batch and online feature code drifts apart; feature stores define each feature once for both, and you still compare distributions.
- **Reproducibility.** Record input snapshot and code versions per training set.

### Serving derived output

Publish a validated snapshot by switching an authoritative pointer. Readers see old or new data rather than partially built tables.

Batch jobs often build what an online system reads: a search index, a recommendations table, a precomputed key-value store. Writing into the live database record by record is a bad idea: slow, able to overload the database serving users, and a failed or retried task leaves partial or duplicate writes visible. Instead build immutable files (index segments, SSTables, Parquet), validate, then atomically switch the serving system to the new version; rollback flips the pointer back. This is the batch form of Chapter 13's derived data.

## Common mistakes and exam traps

- **Averaging averages**: correct only for equal group sizes. Carry (sum, count).
- **Combiners with non-decomposable functions** (median, order-dependent "last value"), or assuming a combiner runs exactly once.
- **"Small" broadcast tables without arithmetic** (size × executors; must fit in each task's memory).
- **Partitioned joins on mismatched partitioning** silently miss matches.
- **Non-deterministic tasks** (clock, unseeded randomness, unordered-set iteration, external side effects) break retries and speculation.
- **Assuming atomic directory rename on object stores**; commit with a manifest.
- **Ignoring skew**: job time is the *slowest* task's time.
- **Writing record by record into the live serving database** instead of swapping a snapshot.
- **`uniq` without `sort`**: it merges only *adjacent* duplicates.
- **Confusing scheduler (who runs where) with orchestrator (what runs after what).**

## Takeaway

Use immutable inputs and safely published outputs, and account for shuffle, skew, and bounded memory.

Cheat sheet:

| Concept | Key fact |
|---|---|
| Batch job | Bounded input → derived output; judged by throughput; rerunnable if inputs are immutable |
| Hash vs sort | Hash: O(distinct keys) memory. External sort: about N/M runs + k-way merge, bounded memory |
| DFS (HDFS) | 128 MB blocks, 3× replication or erasure coding, NameNode metadata, data locality |
| Object store | Flat keys, immutable whole objects, no atomic rename → commit via manifest (Iceberg/Delta/Hudi) |
| Scheduler vs orchestrator | YARN/Kubernetes place tasks; Airflow-style tools run the DAG of jobs |
| MapReduce | map → partition hash(k) mod R → sort/spill → shuffle (M×R segments) → reduce per key |
| Combiner | Only associative, commutative partial aggregates; may run 0..n times |
| Dataflow engine | Operator DAG, fused narrow stages, shuffle only on key change, lineage recomputation |
| Failure maths | P(≥ 1 of n fails) = 1 − (1 − p)ⁿ; expected failures = n·p → retry tasks, not jobs |
| Sort-merge join | Shuffle both sides by key; works at any size |
| Broadcast hash join | Small side copied to every task; big side not shuffled |
| Partitioned hash join | Both sides pre-partitioned identically; join bucket i with bucket i; no shuffle |
| Skew | Sample; salt hot keys and replicate the other side; two-stage aggregation |
| Outputs | Write immutable files, validate, then atomically switch a pointer or manifest |

## Check yourself

Can mean of worker means give a global mean? Answer: only when group sizes match; merge sum/count pairs instead.

#### Practice problems

**1. Mean of means.** Worker A holds 4 records summing to 100; worker B holds 1 record with value 50. Compute the mean of the two worker means and the true mean. What should each worker send instead?

**Solution.** A's mean is 100/4 = 25 and B's is 50/1 = 50, so the mean of means is (25 + 50)/2 = 37.5. The true mean is (100 + 50)/(4 + 1) = 150/5 = 30. Each worker should send (sum, count): (100, 4) and (50, 1). The merge adds them component-wise to (150, 5) and divides once. Because this merge is associative and commutative, it also works as a combiner.

**2. Combiner safety.** For each reduce function, say whether it can be used directly as a combiner: (a) count, (b) max, (c) mean, (d) median, (e) number of distinct users.

**Solution.** (a) Yes, partial counts add. (b) Yes, max of maxes. (c) Only by emitting (sum, count) and dividing in the reducer. (d) No: the median of medians is not the median, and no fixed-size summary gives it exactly (sketches like t-digest approximate it). (e) Not as counts, since partial distinct sets overlap; emit ID sets (exact, barely smaller) or HyperLogLog sketches (mergeable, approximate).

**3. Pick a join.** A 2 TB fact table of orders is joined with a customers table on 100 executors with 8 GB of memory each. Which algorithm would you use if (a) customers is 300 MB, (b) customers is 400 GB, (c) both tables were written by earlier jobs as 64 buckets by `hash(customer_id) mod 64`?

**Solution.** (a) Broadcast hash join: 300 MB fits in 8 GB, and broadcasting moves 100 × 300 MB = 30 GB, far less than shuffling 2 TB. (b) 400 GB fits in no executor: shuffle both sides by customer_id (sort-merge or shuffle hash join). (c) Bucketed (partitioned) hash join with no shuffle: task i joins bucket i of each side, holding 400 GB / 64 ≈ 6.25 GB of customers at size (b) or about 4.7 MB at size (a). Valid only because both sides used the same function and bucket count.

**4. Skew arithmetic.** 10⁹ records are grouped by key over 200 reducers. One key holds 30 % of the records and the rest spread evenly. (a) How many records land on the hot reducer, compared with the mean? (b) If the hot key is salted over 100 distinct reducers, what is the new maximum?

**Solution.** (a) Mean = 10⁹ / 200 = 5×10⁶. The hot reducer gets 3×10⁸ plus its 1/200 share of the other 7×10⁸ (3.5×10⁶): 3.035×10⁸, about 60.7× the mean, and the job waits for it. (b) Each of the 100 reducers gets 3×10⁸ / 100 = 3×10⁶ hot records plus 3.5×10⁶ others = 6.5×10⁶, 1.3× the mean. A tiny second stage merges the 100 partials (in a join, the other side's hot row is replicated 100 times instead).

**5. Why retry tasks?** A job has 5000 tasks, each failing independently with probability 0.0002. What is the probability that a run sees at least one failure, and why does that argue for retrying tasks rather than jobs?

**Solution.** P = 1 − 0.9998⁵⁰⁰⁰ ≈ 0.632 (since (1 − p)ⁿ ≈ e^(−np) = e^(−1) ≈ 0.368). Two runs in three see a failure, yet only 5000 × 0.0002 = 1 task fails on average. Retrying it costs about 1/5000 of the job; restarting jobs would succeed only 37 % of the time and discard completed work.

**6. Determinism.** A reduce task gives each output row `id = random.random()` and stamps `processed_at = now()`. The engine reruns one failed reduce task and also runs a slow one speculatively. What goes wrong, and how do you fix it?

**Solution.** The rerun yields different IDs and timestamps. If downstream tasks already consumed the first attempt's output (possible in pipelined engines), the copies disagree; under speculation the winning attempt is arbitrary, so output is not reproducible. Fix: derive IDs from the input (hash of key, or partition number plus position), seed randomness from the partition ID, and take timestamps from the data or one job-level parameter (the logical run date).

**7. Safe publication.** A nightly job writes a recommendations table that the website reads. Describe a publication scheme on an object store that never shows readers a half-written table and allows rollback.

**Solution.** Write the run's files under a unique prefix containing the run ID, never overwriting. After all tasks commit, validate (row counts, null rates, comparison with yesterday). Publish by atomically writing a pointer or manifest, `current → run-2026-03-03`, via one object write or a catalog compare-and-swap (as Iceberg and Delta do). Readers resolve the pointer once per query, seeing old or new, never partial. Rollback re-points to the previous prefix; old prefixes are garbage-collected later.

## Paired lab

Merge sum/count pairs without averaging group averages. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/11-batch.py)
- [Rust source](../examples/rust/11-batch.rs)
