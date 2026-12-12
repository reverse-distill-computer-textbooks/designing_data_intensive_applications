# 1. Trade-Offs in Data Systems Architecture

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch01.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After this chapter you should be able to:

- Classify a workload as operational (OLTP) or analytical (OLAP) from its access pattern, and explain why one engine rarely serves both well.
- Describe how data moves from operational databases into a warehouse or lake (ETL, ELT, CDC) and estimate how stale the copy can be.
- Tell a system of record from derived data, and say what has to happen when the derived copy and the source disagree.
- Weigh managed cloud services against self-hosting, and explain what separating storage from compute buys and costs.
- Argue for or against distributing a system, using failure, latency and team-ownership arguments rather than fashion.
- Name the legal and social constraints (for example GDPR's data minimisation and erasure rights) that shape where data may live and how long it may be kept.

The theme of the whole book starts here: there is no best architecture, only trade-offs that fit a particular workload, team and set of constraints. A *data-intensive* application is one where the hard part is the amount, complexity or rate of change of the data, not raw CPU.

## Operational and analytical workloads

Most organisations run two very different kinds of data processing. **Operational** (transaction processing, OLTP) systems sit behind the application: a user clicks "buy", and the system reads and writes a handful of records that belong to that user, right now. **Analytical** (OLAP) systems answer questions about the business: "what was revenue by product category per week last quarter?" They read a large fraction of the history, but return a small, aggregated answer.

OLTP and OLAP describe *workload shapes*, not permitted SQL syntax. The same `SELECT ... GROUP BY` can be cheap on a 1,000-row table and ruinous on a billion-row one. "Transaction" here originally meant a commercial transaction (a sale, a payment); it does not have to mean an ACID transaction (Chapter 8), although OLTP databases usually provide them.

### Transactions versus analytics

| Property | Operational (OLTP) | Analytical (OLAP) |
|---|---|---|
| Typical request | Look up / update a few records by key | Scan and aggregate many records |
| Rows touched per request | 1 to hundreds | Millions to billions |
| Writes | Random, low-latency inserts and updates from users | Bulk import (batch ETL) or an event stream |
| Who issues queries | End users, through application code | Analysts, data scientists, dashboards, ML pipelines |
| Query set | Fixed, known in advance, written by developers | Ad hoc, exploratory, changes daily |
| Data represented | Current state | History of events over time |
| Latency target | Milliseconds | Seconds to minutes acceptable |
| Typical data size | Gigabytes to terabytes | Terabytes to petabytes |
| Bottleneck | Index lookups, concurrency control | Bytes scanned, decoded and shuffled |
| Storage layout (Ch. 4) | Row-oriented, B-tree or LSM indexes | Column-oriented, compressed |

Why not run both on one database? Three reasons:

1. **Resource interference.** A quarterly-revenue scan reads gigabytes and evicts the hot pages that the checkout path relies on. Checkout latency spikes while the report runs.
2. **Different optimal layouts.** OLTP wants a whole row together (fetch one order); OLAP wants one column together (sum one field over all orders). Chapter 4 covers this in detail.
3. **Different schema needs.** Operational schemas are normalised and shaped around the application; analysts want data combined from many sources and reshaped for analysis (star schemas, Chapter 3).

Systems that try to serve both at once are called **HTAP** (hybrid transactional/analytical processing). They exist and are useful, usually by keeping a row store and a columnar replica of the same data inside one product, but they do not remove the need to integrate data from *many* operational systems.

A separate analytics pipeline is not free: it costs freshness (the copy lags), money and maintenance. Keep a single engine while it meets your isolation and latency targets. Split when measurements show interference.

#### Worked example 1: point lookup versus quarterly scan

An online shop takes 100 orders per second on average. Each order row is 200 bytes. Compare the I/O of (a) a checkout looking up one order by ID with (b) "revenue by category for the last 90 days".

```text
Rows in 90 days      = 100 orders/s × 86,400 s/day × 90 days = 777,600,000 rows
(a) Point lookup     : B-tree of depth 4 with 8 KiB pages → 4 × 8,192 = 32,768 bytes read
(b) Row-store scan   : 777,600,000 × 200 B = 155.52 GB
    Column-store scan: only order_date (4 B), category_id (4 B), amount (8 B) are needed
                       777,600,000 × 16 B = 12.44 GB   (≈ 2.49 GB if columns compress 5:1)
At a sequential scan rate of 1 GB/s:
    row store    ≈ 155.5 s
    column store ≈ 12.4 s uncompressed, ≈ 2.5 s compressed
Ratio of bytes (b, row store) / (a) = 155.52e9 / 32,768 ≈ 4.7 million
```

Check: 100 × 86,400 = 8,640,000 rows/day; × 90 = 777,600,000. The report reads about 4.7 million times as much data as a checkout. Running a few of those reports on the checkout database during the day is exactly the interference that motivates a separate warehouse.

### Warehouses

A **data warehouse** is a separate database that analysts can query freely without affecting operational systems. It holds a read-only copy of data from all the operational systems in the company (sales database, inventory, CRM, payment provider, web logs, and so on), combined into one schema designed for analysis.

**ETL (extract, transform, load).** Data is *extracted* from operational databases (periodic dumps or a continuous stream of changes), *transformed* into an analysis-friendly schema (cleaned, deduplicated, joined, keys mapped to the warehouse's surrogate keys), and *loaded* into the warehouse.

**ELT (extract, load, transform).** Raw data is loaded first and transformed later inside the warehouse using its own SQL engine. ELT became popular because cloud warehouses have cheap, elastic compute, and keeping the raw copy lets you re-run a transformation when you discover a bug.

**Change data capture (CDC)** streams each committed write from an operational database's log to the warehouse continuously, instead of taking periodic dumps (Chapter 12). It lowers lag but adds a streaming pipeline to operate.

Warehouse discipline that exams and practice both care about:

- **Define a lag target** ("dashboard data at most 2 hours old") and monitor it.
- **Reconcile counts** between source and warehouse, especially after backfills. A completed import job is not proof that every source event was exported.
- **Make loads idempotent** (re-running a load for the same day replaces rather than duplicates it), so a failed job can simply be retried.

#### Data lakes and what came after

A warehouse's relational schema suits business analysts using SQL, but not data scientists who want raw logs, images or text to train models. A **data lake** is a central repository that stores files in whatever form they arrive (JSON, CSV, Parquet, images), usually in an object store such as Amazon S3. It does not impose a schema on write: the consumer decides how to interpret the files (*schema-on-read*, see Chapter 3). The cost is that a lake without curation becomes a "data swamp" where nobody knows which file is authoritative.

Later developments blur the lines:

- **Lakehouse**: open columnar files (Parquet) in object storage plus a table format (such as Apache Iceberg or Delta Lake) that adds schemas, transactions and time travel, queried by warehouse-style engines.
- **Streaming analytics**: events are processed within seconds rather than in nightly batches (Chapters 12-13).
- **Reverse ETL**: results computed in the warehouse (for example a churn score per customer) are pushed *back* into operational systems such as a CRM.
- **ML pipelines and feature stores**: the warehouse or lake also feeds model training and serving.

#### Worked example 2: how stale is the warehouse?

A batch ETL job starts every 60 minutes. It snapshots the source at the start, then extract takes 10 min, transform 15 min and load 5 min (30 min in total). How old is the newest data visible in the warehouse?

```text
Job duration d = 10 + 15 + 5 = 30 min, interval T = 60 min
Just after a load completes : newest visible data was snapshotted 30 min ago   → staleness = d = 30 min
Just before the next load   : that same snapshot is now 30 + 60 = 90 min old  → staleness = d + T = 90 min
Staleness rises linearly between the two, so the time-average is d + T/2 = 30 + 30 = 60 min
Run every 30 min instead (T = d = 30): min 30, max 60, mean 45 min
```

Lesson: running the job more often only shrinks the T part; staleness can never drop below d. To go lower you must make the pipeline itself faster, or switch to CDC/streaming. And you cannot simply set T < d: a job that takes longer than its interval overlaps its own next run (or is skipped), which is a classic operational trap.

### Authoritative and derived state

A **system of record** (source of truth) holds the authoritative version of a fact. When new data arrives (a user signs up) it is written there first, each fact is represented exactly once (typically normalised), and if anything disagrees with it, the system of record wins by definition.

**Derived data** is the result of taking existing data and transforming or processing it: a cache, a search index, a denormalised table, a materialised view, a recommendation model, a warehouse table. If you lose it, you can *rebuild* it from the source by re-running the documented transformation. Derived data is redundant on purpose, usually to make some read fast.

Rules of thumb:

- Choose exactly one system of record for each kind of fact. Two "authoritative" copies with no rule for which wins is a design bug.
- Record how each derived dataset is produced, so it can be rebuilt and checked.
- The distinction is about *how a system is used*, not what product it is. PostgreSQL can be a system of record in one company and a derived reporting replica in another.
- Deletion must propagate: removing a user's record from the source is not enough if the search index, the cache, the warehouse and the backups still have it (see Legal and social constraints).

Derived data is the main subject of Chapters 11-13; keep this distinction in mind throughout the book.

## Managed cloud or self-hosted

For each component you can **build** it, **self-host** existing software (on your own hardware or on rented VMs), or **use a managed cloud service** where the provider runs the software for you (a managed database, object store, queue). Compare costs under actual load and actual incident staffing, not the price of one virtual machine.

### Managed service trade-offs

Advantages of managed services:

- The provider handles routine operations: installation, patching, backups, replacement of failed hardware, often replication and failover.
- **Elasticity**: you can scale up for a spike and back down, paying for what you use. For variable or unpredictable load this is much cheaper than buying hardware for the peak.
- Small teams get access to expertise and scale they could not build.

Disadvantages and risks:

- **Cost at steady, predictable load** can exceed self-hosting, because you pay the provider's margin continuously.
- **Lock-in**: proprietary APIs and data formats make migration expensive; **egress fees** for moving data out add to that (for example, 50 TB at a hypothetical 0.09 USD/GB = 50,000 × 0.09 = 4,500 USD just to move it once).
- **Less control**: you cannot fix a bug yourself, add a missing feature, or inspect the system when it misbehaves; you depend on the provider's support and status page.
- **Shared fate**: a provider outage takes down many customers at once, and you cannot speed up its recovery.
- **Compliance**: the provider becomes a processor of your regulated data.

What does *not* move to the provider: your schema design, your capacity planning, testing that restore actually works, handling of provider failures, security of your credentials and access policies.

#### Worked example 3: break-even between managed and self-hosted

A team needs a three-node database cluster running all month (730 hours). Hypothetical prices: managed service 1.20 USD per node-hour; equivalent VMs 0.60 USD per node-hour; an engineer's time costs 100 USD/hour.

```text
Managed          = 3 × 1.20 × 730 = 2,628 USD / month
Self-hosted VMs  = 3 × 0.60 × 730 = 1,314 USD / month
Difference       = 1,314 USD / month
Break-even staff time = 1,314 / 100 ≈ 13.1 hours / month
```

If running the database yourself (patching, backups, restore drills, on-call, upgrades) takes more than about 13 hours a month, the managed service is cheaper overall. With realistic on-call duties it usually does at this size; at hundreds of nodes the comparison can flip. The point of the exercise is the method: include people, not just machines.

### Cloud-native architecture

Simply running old software on rented VMs ("lift and shift") is not cloud-native. **Cloud-native** systems are designed around the services a cloud provides. They are built in layers: higher-level services (a cloud data warehouse) are built on lower-level ones (object storage, block storage, managed queues), instead of each node managing its own local disks.

**Separation of storage and compute** is the key idea:

- Traditional databases store data on the local disks of the machine that executes queries. Adding query capacity means adding machines *and* moving data onto them.
- Cloud-native warehouses keep the data in a shared object store (S3-like), and run stateless or nearly stateless compute nodes that read from it. Compute can scale up for a heavy query and down to zero at night, independently of how much data is stored. Several compute clusters can read the same data.
- Costs: every read is now a network round trip with higher latency than a local SSD, so these systems need local caching and careful file layout. Object stores are not POSIX file systems: no in-place partial updates, no cheap atomic rename of a directory, objects are written whole. Consistency guarantees vary by service, so check them rather than assume.

Related ideas: **multitenancy** (one system serves many customers on shared hardware, so it must isolate their performance and data), and the replacement of local disks by network-attached block storage that survives the loss of the VM.

### Operating cloud deployments

Operations did not disappear with the cloud; it changed shape. DevOps and **SRE** (site reliability engineering) practices emphasise automation, monitoring, and treating machines as replaceable ("cattle, not pets"). New concerns arise:

- **Cost management** becomes an engineering task (billing is per request and per byte, so a bad query has a price tag).
- **Capacity planning** becomes elastic, but quotas and provider limits remain.
- **Dependency monitoring**: track the provider services you rely on, and set error budgets (Chapter 2).
- **Recovery drills**: test restore with credentials and tooling that survive a regional outage. A backup without a tested recovery path is not a recovery plan.

## Distributed or one node

A **distributed system** involves several machines communicating over a network (each running a *node*). Reasons to distribute:

- **Inherent distribution**: users on different devices, collaboration between parties.
- **Requests between cloud services**: data lives in one service and is processed in another.
- **Fault tolerance / high availability**: keep working when one machine or datacenter fails (Chapter 6).
- **Scalability**: data volume or load exceeds one machine (Chapter 7).
- **Latency**: put servers near users around the world.
- **Elasticity**: add and remove machines as load changes.
- **Specialised hardware**: GPUs for one part, large memory for another.
- **Legal compliance**: data residency laws may require data about a country's residents to stay in that country.
- **Sustainability**: run flexible jobs where and when low-carbon energy is plentiful.

First establish a single-node baseline. A single modern machine with hundreds of GB of RAM and many cores can handle very large workloads, and single-node systems are simpler to reason about, cheaper to operate, and avoid a whole class of failures. Multiple machines are justified by measurable capacity, resilience, latency or legal requirements.

### Distribution hazards

Once you distribute, you inherit problems that do not exist on one machine (Chapter 9):

- **Network requests can fail or time out.** A timeout does not tell you whether the remote operation ran. Retrying blindly can apply it twice. Use an explicit idempotency contract (for example an idempotency key, Chapter 5), not merely a longer deadline.
- **Latency is variable**: a network call is orders of magnitude slower than a local function call, and occasionally very slow.
- **Partial failure**: some nodes work while others do not, and you may not be able to tell which.
- **Troubleshooting is harder**: you need distributed tracing to follow a request across services.
- **Consistency across services**: keeping data consistent across several services' databases requires coordination (distributed transactions or carefully designed eventual consistency), which is hard and expensive.

#### Worked example 4: availability of a chain of services

A user request must call five services in sequence, and fails if any one fails. Each service is independently available 99.9% of the time.

```text
P(request succeeds) = 0.999^5 = 0.995010   (≈ 99.50%)
Unavailability      = 1 − 0.995010 = 0.004990
Over a 30-day month (43,200 min): 0.004990 × 43,200 ≈ 215.6 min of failed requests,
versus 43.2 min for a single 99.9% service.
For 10 services in series: 0.999^10 ≈ 0.99004, about 430 min per month.
```

Check: 0.999² = 0.998001, 0.999⁴ = 0.996006, × 0.999 = 0.995010. Splitting a monolith into many synchronously dependent services multiplies failure probabilities (assuming independence; correlated failures change the numbers). Contrast redundancy: three *independent* replicas each 99% available give 1 − 0.01³ = 99.9999%, because only one needs to be up.

### Microservices and functions

A **microservices** architecture decomposes an application into many services, each with one well-defined purpose, owned by one team, deployed independently, and usually with its own database that other services must not access directly (they go through its API).

- Benefits: teams can work and deploy independently; each service can scale and choose technology separately; the API is an explicit contract. It is primarily a solution to an *organisational* problem (many teams), and is often overkill for a small company.
- Costs: every inter-service call is a network call (failures, latency, retries); APIs must evolve compatibly (Chapter 5); testing and debugging span many deployments; infrastructure for deployment, discovery and tracing is needed. Avoid splitting an invariant that spans several records (for example "seat sold at most once") across services without an explicit coordination design.

**Serverless** or **function-as-a-service (FaaS)** goes further: you upload code, and the platform allocates and scales execution automatically, billing per invocation or per unit of execution time. You do not manage servers, but there still are servers. Typical constraints: limited execution time, cold-start latency, no local state between invocations (state lives in external storage). The word "serverless" is also used more broadly for any usage-billed service that scales to zero, such as some cloud databases.

### Cloud versus tightly coupled computing

Not all large-scale computing looks like the cloud.

- **High-performance computing (HPC)** / supercomputers run compute-heavy scientific jobs (weather simulation, molecular dynamics). Nodes are tightly coupled through fast specialised interconnects and often exchange data in lockstep. A typical fault strategy is to **checkpoint** the job's state periodically, and if any node fails, stop the whole job and restart from the last checkpoint. Batch jobs can be paused without harming users.
- **Cloud data systems** serve users online and cannot stop the world when a node fails. They are built from commodity machines in separate failure domains connected by a shared datacenter network, and they must tolerate faults while continuing to serve (rolling upgrades, replication).

An embarrassingly parallel scan (each worker processes its own files, no communication) suits commodity cloud clusters; a synchronous simulation where every step needs every neighbour's result suits HPC. The book's techniques mostly target the cloud/online style, though batch processing (Chapter 11) shares ideas with HPC.

## Legal and social constraints

Data about people is not just bytes; laws and ethics constrain what you may store and how.

- **GDPR (EU General Data Protection Regulation)** and similar laws (for example the California Consumer Privacy Act) give individuals rights over their personal data, including access to it and, in many cases, erasure (the *right to be forgotten*).
- **Purpose limitation and data minimisation**: personal data should be collected for specified purposes and be adequate, relevant and limited to what is necessary for them. This directly conflicts with the "store everything, it might be useful later" culture of data lakes and big data.
- **Storage limitation**: keep personal data no longer than needed; define retention periods and enforce them.
- **Data residency / jurisdiction**: some data may only be stored or processed in certain countries.
- **Architecture consequences**: erasure must reach every copy: replicas, caches, search indexes, warehouse tables, ML training sets, logs, backups and audit exports. Immutable designs (append-only logs, event sourcing; Chapters 3 and 12) make deletion hard; techniques include compaction that drops deleted records and **crypto-shredding** (encrypt each person's data with their own key and delete the key). Specify retention and jurisdiction boundaries *before* creating copies, and keep a data inventory of where every copy lives.
- **Cost-benefit thinking**: storing data has a cost beyond disk space: liability if it leaks, risk to the people it describes, and compliance work. Sometimes the right decision is not to collect it at all. Chapter 14 returns to these ethical questions.

#### Worked example 5: a deletion inventory

A user asks for their account to be erased. The service's data flows are: primary Postgres database → CDC → Elasticsearch search index; Postgres → nightly ELT → warehouse; Postgres → read-through Redis cache (TTL 24 h); nightly full backups kept 35 days; application logs that include user IDs and email addresses, kept 90 days.

```text
Copy              Action                                           Done when
Postgres          delete rows                                      immediately
Elasticsearch     CDC propagates the delete                        seconds to minutes
Redis cache       explicit invalidation (do not wait for the TTL)  immediately
Warehouse         delete/anonymise in raw and modelled tables;     next run; verify by query
                  rebuild models trained on that data
Backups           cannot edit; rely on 35-day expiry, document     ≤ 35 days
                  the policy, re-apply deletions after any restore
Logs              stop logging emails (minimisation);              ≤ 90 days
                  otherwise rely on retention expiry
```

The worst case for full erasure is set by the longest retention (90 days here), which is why minimisation (not logging emails in the first place) is the cheapest fix.

## Common mistakes / exam traps

- **"OLAP means SQL with GROUP BY."** No: OLTP vs OLAP is about access pattern (few rows by key vs many rows scanned), users and freshness, not syntax.
- **"A warehouse is just a backup of production."** It is a reshaped, integrated, read-optimised copy of *many* sources, built for queries, and usually lags.
- **"ETL finished, so the data is complete."** A job's success does not prove every source event arrived; reconcile counts.
- **Confusing ETL and ELT.** The order matters: ELT loads raw data first and transforms inside the warehouse, keeping raw data for reprocessing.
- **Treating a cache or search index as authoritative.** Derived data can be rebuilt from the system of record; if they disagree, the source wins.
- **"Cloud is always cheaper"** (or always more expensive). It depends on load shape (elastic vs steady), scale and staff cost.
- **"Serverless means no servers."** It means you do not manage them; there are limits (cold starts, time limits, no local state).
- **"Object storage is a file system."** No in-place updates or atomic directory renames; higher latency per request.
- **Splitting into microservices to gain availability.** Serial dependencies multiply failure probability (0.999⁵ ≈ 0.995).
- **"A timeout means the operation failed."** It may have succeeded; retries need idempotency.
- **"Deleting the row satisfies erasure."** Copies in indexes, caches, warehouses, logs and backups count.
- **Scheduling a batch job more often than it takes to run.** Staleness never drops below the job duration, and the runs overlap.

## Takeaway

Separate serving, analytical, and authority concerns before deciding where to run the system.

Cheat sheet:

```text
OLTP: few rows by key, low latency, current state, end users, row store + indexes
OLAP: many rows scanned, aggregates, history, analysts, column store; bottleneck = bytes scanned
HTAP: one product serving both, usually with two internal layouts
Warehouse: integrated read-only copy of many sources, schema for analysis (star schema)
ETL: transform before load | ELT: load raw, transform inside warehouse | CDC: stream changes
Data lake: raw files in object storage, schema-on-read; lakehouse = lake + table format
Batch staleness: min d, max d + T, mean d + T/2   (d = job duration, T = interval, need d ≤ T)
System of record: authoritative, written first | derived data: rebuildable, redundant
Managed vs self-hosted: elasticity, ops offload vs cost at steady load, lock-in, egress, control
Separation of storage and compute: scale independently; pay in network latency, need caching
Serial availability: A = ∏ Aᵢ     | redundant replicas: A = 1 − ∏ (1 − Aᵢ)
Distribute for: fault tolerance, scale, latency, elasticity, legal, inherent distribution
Microservices: organisational scaling; cost = network, API evolution, cross-service invariants
Serverless/FaaS: per-invocation billing, autoscale, stateless, cold starts
HPC: tightly coupled, checkpoint and restart | cloud: commodity, keep serving through faults
GDPR: purpose limitation, data minimisation, storage limitation, erasure → inventory every copy
```

## Check yourself

**1. (Recall, from the original notes.)** Why split the checkout database from a monthly sales dashboard?

**Solution.** To isolate scan resource consumption: the dashboard's large scans compete for I/O, CPU and cache with latency-sensitive checkout lookups, and a columnar warehouse serves those scans far more efficiently. The price is ingestion lag, replay and reconciliation work, and a second system to operate.

**2. (Classification.)** Classify each workload as OLTP or OLAP and give one reason: (a) showing a customer their last 10 orders; (b) computing average basket size per country per month over three years; (c) decrementing stock when an item is bought; (d) a data scientist exploring which features predict churn.

**Solution.** (a) OLTP: a key-based lookup of a few rows for one user with millisecond latency. (b) OLAP: scans years of orders and returns a small aggregate. (c) OLTP: a small, latency-sensitive write that must be correct under concurrency. (d) OLAP: ad hoc, exploratory reads over large history, typically on a warehouse or lake rather than the production database.

**3. (Arithmetic.)** A table of 2 billion rows has 40 columns of 8 bytes each. A query sums one column filtered by a second column. How many bytes does a row store scan, and how many does a column store scan (no compression)? If the column store achieves 8:1 compression on those two columns, what is the scan time at 2 GB/s?

**Solution.** Row size = 40 × 8 = 320 B, so the row store reads 2×10⁹ × 320 B = 640 GB. The column store reads two columns: 2×10⁹ × 16 B = 32 GB, i.e. 20 times less. Compressed 8:1: 32 / 8 = 4 GB, and 4 GB ÷ 2 GB/s = 2 s (versus 640 / 2 = 320 s for the row store).

**4. (Staleness.)** A nightly ELT job starts at 01:00, snapshots the source, and takes 3 hours. An analyst queries at 17:00. What is the age of the newest data they see? What are the minimum, maximum and average staleness over a day?

**Solution.** d = 3 h, T = 24 h. The 01:00 snapshot becomes visible at 04:00; at 17:00 it is 16 h old. Minimum = d = 3 h (at 04:00), maximum = d + T = 27 h (just before 04:00 the next day), average = d + T/2 = 3 + 12 = 15 h.

**5. (System of record.)** A company stores products in PostgreSQL, indexes them in Elasticsearch, and caches product pages in Redis. A bug corrupts the Elasticsearch index. What should happen, and what design decision makes that possible?

**Solution.** Elasticsearch and Redis hold derived data; PostgreSQL is the system of record. Rebuild the index by re-reading all products from PostgreSQL and re-running the documented indexing transformation (or replaying the CDC stream from the start), and invalidate cached pages that may have been built from bad search results. This works only because every product write goes to PostgreSQL first and the transformation is reproducible. If some fields were written only to Elasticsearch, they would be lost.

**6. (Cost trade-off.)** Traffic to a ticketing site is 50 requests/s most of the year but 5,000 requests/s for a few hours when popular tickets go on sale. Argue whether elastic managed services or owned hardware fit better.

**Solution.** The peak is 100 times the base load. Owned hardware must be sized for the peak, so about 99% of it would sit idle most of the year (50/5,000 = 1% utilisation). Elastic services let capacity follow demand and charge mainly for what is used, so they fit this bursty profile. Caveats: autoscaling must react fast enough (pre-scale before a known sale), and per-request pricing during the spike must be budgeted. A steady 5,000 requests/s workload would make owned or reserved capacity more attractive.

**7. (Availability.)** A page needs data from four services called in parallel, and fails if any of them fails; each is 99.95% available. Separately, the session store has two independent replicas, each 99% available, and works if either is up. What is the availability of each part, and of the whole page (assuming independence)?

**Solution.** Services: 0.9995⁴ ≈ 0.998001 (calling them in parallel improves latency, not availability: all four are still required). Session store: 1 − 0.01² = 0.9999. Whole page: 0.998001 × 0.9999 ≈ 0.997902, about 99.79%, i.e. (1 − 0.997902) × 43,200 ≈ 90.6 minutes of failure in a 30-day month.

**8. (Design argument.)** A five-person startup proposes 12 microservices "for scalability". Give two arguments against and say when microservices would make sense.

**Solution.** (1) Microservices mainly solve an organisational problem (many teams deploying independently); with five people they add deployment, monitoring and API-versioning overhead with no matching benefit. (2) Every boundary turns a function call into a network call that can time out, adds latency, and lowers availability when calls are chained (worked example 4); cross-service invariants (such as inventory and order consistency) then need coordination. A single well-structured service on one database is simpler and scales a long way vertically. Microservices become sensible when many teams need to ship independently or components have genuinely different scaling or technology needs.

**9. (Legal.)** Explain why data minimisation conflicts with a "keep every raw event forever in the lake" policy, and give two technical measures that reconcile analytics with erasure requests.

**Solution.** Minimisation says to collect and keep only personal data that is necessary for a stated purpose; keeping all raw events forever "in case" violates both purpose limitation and storage limitation, and makes erasure harder because more copies exist. Measures: (a) retention periods with automated expiry, and pseudonymise or aggregate data before it enters the lake so analytics does not need direct identifiers; (b) crypto-shredding: encrypt each person's data with a per-person key and delete the key on erasure, making every copy (including backups and immutable logs) unreadable. A data inventory of every copy is a prerequisite for both.

## Paired lab

Compare push and pull work for a derived feed. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/01-architecture.py)
- [Rust source](../examples/rust/01-architecture.rs)
