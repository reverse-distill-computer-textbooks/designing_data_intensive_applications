# 2. Defining Nonfunctional Requirements

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch02.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After this chapter you should be able to:

- Turn a vague goal ("the feed must be fast") into measurable requirements: load parameters, a latency percentile, a freshness target, an availability target.
- Compare fan-out on write with fan-out on read for a social feed, using back-of-the-envelope load arithmetic, and explain the hybrid approach.
- Distinguish latency, response time and service time; compute median and high percentiles from a sample; explain tail latency amplification with 1 − (1 − p)ⁿ.
- Define SLI, SLO, SLA and error budget, and convert an availability target into allowed downtime.
- Distinguish faults from failures, classify hardware, software and human faults, and name mitigations for each.
- Describe load and scaling options (vertical vs horizontal; shared-memory, shared-disk, shared-nothing) and the three aspects of maintainability: operability, simplicity, evolvability.

**Functional** requirements say *what* the system does (show a user the posts of the people they follow). **Nonfunctional** requirements say *how well*: performance, reliability, scalability, maintainability, and also security, compliance and cost. They are what this book is mostly about, and they are only useful when they are stated as numbers against a described workload.

## Designing a social-feed workload

The chapter's running case study is a social network in which users post short messages and read a *home timeline* (feed) of recent posts from the accounts they follow. Define latency, freshness, and update cost independently, and compare designs on the same input trace rather than by abstract system names.

### Users, posts, and edges

A minimal relational schema:

```sql
CREATE TABLE users   (user_id INTEGER PRIMARY KEY, handle TEXT UNIQUE NOT NULL);
CREATE TABLE follows (follower_id INTEGER REFERENCES users,
                      followee_id INTEGER REFERENCES users,
                      since TEXT,
                      PRIMARY KEY (follower_id, followee_id));
CREATE TABLE posts   (post_id INTEGER PRIMARY KEY, author_id INTEGER REFERENCES users,
                      created_at TEXT NOT NULL, body TEXT NOT NULL);
CREATE INDEX posts_by_author ON posts(author_id, created_at);
```

The `follows` table defines a **directed graph**: an edge (a, b) means a follows b; b need not follow back. A user's home timeline is a top-k query over the posts of everyone they follow:

```sql
SELECT p.post_id, u.handle, p.created_at, p.body
FROM follows f
JOIN posts p ON p.author_id = f.followee_id
JOIN users u ON u.user_id = p.author_id
WHERE f.follower_id = :me
ORDER BY p.created_at DESC
LIMIT 50;
```

(Run with Python's `sqlite3` on a small dataset where user 1 follows users 2 and 3, it returns their posts newest first and excludes a post by an unfollowed user.) In a real product the query contract also includes visibility rules: blocked users, deleted posts, private accounts. Those filters are part of the requirement, not an afterthought.

### Materializing the feed

There are two basic strategies, and they move work between the write path and the read path.

**Fan-out on read (pull).** Store each post once. When a user opens the feed, look up everyone they follow, fetch their recent posts, and merge them by time (the query above). Posting is cheap (one insert); reading costs one lookup per followed account plus a merge.

**Fan-out on write (push).** Keep a materialised home timeline per user, like a mailbox (a cache of post IDs). When someone posts, insert the post ID into the timeline of *every follower*. Reading is cheap (read one precomputed list); posting costs one write per follower. The timeline is **derived data** (Chapter 1) that can be rebuilt from `posts` and `follows`.

The deciding factor is the **distribution of followers per account**, not the number of users. Most accounts have few followers, but a few celebrities have tens of millions. A celebrity post under pure push means tens of millions of writes, and followers see it late if the fan-out queue backs up.

**Hybrid.** Push posts from ordinary accounts; for accounts above a follower threshold, do not fan out, and instead merge their recent posts at read time. Readers pay a few extra lookups (one per followed celebrity), and the write amplification of celebrity posts disappears.

#### Worked example 1: load arithmetic for the feed

Assumptions (illustrative, not measurements of any real service): 100 million posts per day; 50 million daily active users, each opening the feed 30 times per day; on average a post's author has 200 followers and a user follows 200 accounts; peak load is 3 times the average.

```text
Posts/s (average)       = 100,000,000 / 86,400            ≈ 1,157 posts/s
Posts/s (peak, ×3)                                         ≈ 3,472 posts/s
Timeline reads/s        = 50,000,000 × 30 / 86,400         ≈ 17,361 reads/s

Pure push: timeline inserts/s = 1,157 × 200                 ≈ 231,481 /s  (peak ≈ 694,444 /s)
           cost per read      = 1 list read                 ≈ 17,361 list reads/s
Pure pull: cost per post      = 1 insert                    ≈ 1,157 inserts/s
           cost per read      = 200 per-author lookups      ≈ 17,361 × 200 ≈ 3,472,222 lookups/s

Timeline cache size (push): 800 post IDs × 8 bytes = 6,400 B per user
                            × 50 M active users    = 320 GB  (fits in a RAM cluster)
Celebrity with 30,000,000 followers, fan-out capacity 1,000,000 inserts/s:
                            30,000,000 / 1,000,000  = 30 s until the last follower sees the post
```

Interpretation: reads (17k/s) outnumber posts (1.2k/s) by about 15 to 1, so moving work to the write side (push) makes the hot path cheap: 231k cheap inserts per second instead of 3.5 million lookups per second. But a single celebrity post creates a 30-second burst of 30 million writes. That is why the hybrid exists.

A tiny runnable sketch of the hybrid (threshold of 3 followers, scaled down so it fits in a few lines):

```python
from collections import defaultdict, deque

followers = defaultdict(set)      # author -> followers
following = defaultdict(set)      # user -> authors they follow
posts_by = defaultdict(list)      # author -> [(ts, post_id)]
timeline = defaultdict(lambda: deque(maxlen=800))   # materialised home timelines
CELEB = 3
ops = {"push_writes": 0, "pull_reads": 0}

def follow(u, a):
    followers[a].add(u); following[u].add(a)

def publish(a, ts, pid):
    posts_by[a].append((ts, pid))
    if len(followers[a]) < CELEB:            # ordinary author: fan out on write
        for u in followers[a]:
            timeline[u].appendleft((ts, pid)); ops["push_writes"] += 1

def read_home(u, k=5):
    merged = list(timeline[u])
    for a in following[u]:
        if len(followers[a]) >= CELEB:       # celebrity: merge at read time
            merged += posts_by[a][-k:]; ops["pull_reads"] += 1
    return [pid for ts, pid in sorted(merged, reverse=True)[:k]]

for u in ["u1", "u2", "u3"]: follow(u, "star")
follow("u1", "bob"); follow("u2", "bob")
publish("bob", 1, "p1"); publish("star", 2, "p2"); publish("bob", 3, "p3")
print(read_home("u1"), read_home("u3"), ops)
```

Expected output: `['p3', 'p2', 'p1'] ['p2'] {'push_writes': 4, 'pull_reads': 2}`. Bob (2 followers) is pushed: 2 posts × 2 followers = 4 writes. "star" (3 followers) is never pushed; each of the two reads that involve it pays one pull.

## Performance measurements

Two families of metrics describe performance:

- **Response time**: how long a user waits from sending a request to receiving the answer. Users care about this.
- **Throughput**: requests (or bytes) processed per second. Capacity planning cares about this.

They interact: as offered load approaches the system's capacity, queues build and response times grow sharply even though throughput barely rises. Report the **offered load** (what clients tried to send) alongside the achieved throughput and the latency, otherwise a system that silently drops or delays requests looks good.

### Latency and response

The terms are often mixed up; be precise:

- **Service time**: time the server spends actively processing the request.
- **Queueing delay**: time spent waiting before processing starts (in a network buffer, a thread pool queue, a CPU run queue).
- **Latency**: time during which the request is *latent*, i.e. waiting and not being processed (network transit, queueing).
- **Response time**: what the client sees = service time + queueing delays + network latency (both directions).

**Head-of-line blocking**: a server can process only a few requests in parallel (limited cores or threads), so a few slow requests hold up the fast ones queued behind them. The client sees a slow response even though the fast request's own service time was tiny. This is why response time must be measured on the client side.

#### Queueing intuition (companion material)

A standard result for a single server with random (Poisson) arrivals and exponentially distributed service times, the M/M/1 queue, is that the mean response time is

```text
R = S / (1 − ρ)        S = mean service time, ρ = utilisation = arrival rate × S  (ρ < 1)
```

With S = 10 ms: ρ = 0.5 → 20 ms; ρ = 0.8 → 50 ms; ρ = 0.9 → 100 ms; ρ = 0.95 → 200 ms; ρ = 0.99 → 1,000 ms. Response time explodes as utilisation nears 100%, which is why systems are run with headroom. **Little's law** relates averages for any stable system: L = λ × W (items in the system = arrival rate × time in the system). At 2,000 requests/s and 50 ms mean response time, about 2,000 × 0.05 = 100 requests are in flight at any moment.

### Percentiles

Response times vary from request to request (garbage-collection pauses, packet retransmissions, cache misses, page faults, context switches), so a single number is not enough: think of response time as a **distribution**.

- The **mean** (average) is a poor summary: one very slow request drags it up, and it does not tell you how many users saw that delay.
- The **median** (p50) is the value with half of requests faster and half slower.
- **High percentiles** (p95, p99, p999) describe the **tail**: p99 = 200 ms means 99% of requests took at most 200 ms and 1% took longer.

Tail latencies matter because the slowest requests often belong to the most valuable customers (those with the most data), and because of amplification (below). Very high percentiles (p9999) may be too costly to optimise, because they are dominated by random events outside your control.

**Nearest-rank definition** (one of several conventions): sort the n values ascending and take the value at position k = ⌈p/100 × n⌉ (1-based). Other tools interpolate between neighbouring values, so always state which definition you use. For p99 with 1,000 samples, k = ⌈990⌉ = 990, the 990th sorted value.

#### Worked example 2: percentiles from a sample

Twenty response times in milliseconds:

```text
12 15 11 14 210 13 16 18 12 40 14 13 95 17 15 11 19 14 22 13
sorted: 11 11 12 12 13 13 13 14 14 14 15 15 16 17 18 19 22 40 95 210
         1  2  3  4  5  6  7  8  9 10 11 12 13 14 15 16 17 18 19  20   ← rank

mean = 594 / 20 = 29.7 ms
p50: k = ⌈0.50 × 20⌉ = 10 → 14 ms
p90: k = ⌈0.90 × 20⌉ = 18 → 40 ms
p95: k = ⌈0.95 × 20⌉ = 19 → 95 ms
p99: k = ⌈0.99 × 20⌉ = ⌈19.8⌉ = 20 → 210 ms (the maximum)
```

Observations (all values checked with Python; the sum of the sample is 594):

- The mean (29.7 ms) is twice the median (14 ms) and is not experienced by anyone: 17 of the 20 requests took 22 ms or less.
- With linear interpolation (numpy's default) the results differ: p50 = 14.5, p90 = 45.5, p95 = 100.75, p99 ≈ 188.15. The definition matters most in the tail.
- With only 20 samples, p99 is just the maximum. To estimate p99 meaningfully you need many more than 100 samples; p999 needs many more than 1,000.

**Aggregating percentiles.** You cannot average percentiles from different machines or time windows. Example: host A has 100 samples, 98 of 10 ms and 2 of 500 ms (p99 = 500); host B has 100 samples of 10 ms (p99 = 10). The average of the two p99s is 255 ms, but the p99 of the combined 200 samples is the 198th value, which is 10 ms. The correct approach is to merge the underlying distributions: add up **histograms** (fixed buckets), or use mergeable sketches such as t-digest, HdrHistogram or DDSketch, then read the percentile from the merged structure.

**Tail latency amplification.** When one user request makes n backend calls in parallel and must wait for all of them, it is as slow as the slowest call. If each call independently has probability p of being slow (for example p = 0.01 of exceeding the backend's p99), then

```text
P(user request is slow) = 1 − (1 − p)ⁿ
```

#### Worked example 3: tail latency amplification

```text
p = 0.01 (each backend call is slower than its p99 one time in 100)
n = 1    → 1 − 0.99¹   = 0.0100   (1%)
n = 10   → 1 − 0.99¹⁰  = 0.0956   (≈ 9.6%)
n = 50   → 1 − 0.99⁵⁰  = 0.3950   (≈ 39.5%)
n = 100  → 1 − 0.99¹⁰⁰ = 0.6340   (≈ 63.4%)
Fan-out at which half of user requests are slow: 0.99ⁿ = 0.5 → n = ln 0.5 / ln 0.99 ≈ 68.97 → 69 calls
With p = 0.001 (the backend's p999) and n = 100: 1 − 0.999¹⁰⁰ ≈ 0.0952
Requirement in reverse: for 99% of user requests to see no slow call over n = 100 backends,
each call must be fast with probability 0.99^(1/100) ≈ 0.99990, i.e. backends need p9999-level behaviour.
```

So a backend that is "slow only 1% of the time" makes most user requests slow when the fan-out is large. Mitigations: **hedged requests** (send a duplicate request to another replica if the first has not answered within, say, the p95 time, and use whichever answers first), reducing fan-out, and timeouts with partial results.

### Using latency metrics

- **Measure at the user-facing boundary**, from the client's point of view, not only server-side processing time.
- **Segment** by endpoint, region and customer tier; a single global percentile hides a slow endpoint.
- **Record errors and timeouts** as part of the latency data (a timed-out request should not silently drop out of the sample, which would make the percentile look better).
- **Load testing**: the load generator must send requests independently of response times. A test driver that waits for each response before sending the next request keeps queues artificially short and misses the queueing that real, independent users would experience (this flaw is called *coordinated omission*).
- **Monitor over rolling windows** (for example p50/p99 over the last 10 minutes) on dashboards and alerts.

#### SLIs, SLOs and SLAs

- **SLI (service level indicator)**: a measured quantity, for example "fraction of feed requests answered successfully within 200 ms".
- **SLO (service level objective)**: a target for an SLI over a window, for example "p99 response time < 200 ms and 99.9% of requests succeed, measured over 30 days".
- **SLA (service level agreement)**: a contract with customers that specifies what happens (refunds, credits) if the SLO is missed. SLAs are usually looser than internal SLOs, so you notice trouble before it costs money.
- **Error budget**: 1 − SLO. With a 99.9% success SLO and 1 billion requests a month, the budget is 1,000,000 failed requests. While budget remains, the team can take risks (deploy faster); when it is spent, it prioritises reliability work.

#### Worked example 4: availability targets as downtime

Allowed downtime = (1 − availability) × period. For a 30-day month (43,200 min) and a 365-day year:

| Availability | Per 30-day month | Per year |
|---|---|---|
| 99% | 432 min (7.2 h) | 87.6 h |
| 99.9% | 43.2 min | 8.76 h |
| 99.99% | 4.32 min | 52.6 min |
| 99.999% | 25.9 s | 5.26 min |

Each extra "nine" cuts the budget by a factor of 10. An SLO of 99.95% allows 0.0005 × 43,200 = 21.6 minutes a month: two 15-minute incidents (30 min) already exceed it by 8.4 minutes.

## Reliability and fault tolerance

Informally, a reliable system *continues to work correctly even when things go wrong*: it performs the expected function, tolerates user mistakes, gives good enough performance under expected load and data volume, and prevents unauthorised access.

- A **fault** is when a *component* stops working correctly: a disk dies, a process crashes, a network link drops packets, a bug returns a wrong value.
- A **failure** is when the *system as a whole* stops providing the required service to the user (it misses its SLO).
- A **fault-tolerant** (resilient) system is designed so that certain faults do not become failures. Fault tolerance always refers to particular kinds of faults, up to a certain number: "tolerates the loss of any one node", not "tolerates anything".
- A **single point of failure (SPOF)** is a component whose fault always causes a system failure.

Fault tolerance depends on whether the fault is within the design assumptions. A system that tolerates one dead disk may not tolerate a datacenter fire. **Chaos engineering** deliberately injects faults (killing processes, cutting links) in production-like environments to check that the fault-tolerance machinery actually works and stays exercised. Security is a different matter: if an attacker compromises the system, that usually cannot be undone, so prevention is preferred over tolerance there.

### Tolerance boundaries

Write down which failures the system must survive *together*. Replication only helps if the replicas fail independently:

- Three replicas on one power feed, one rack switch or one availability zone are not three independent replicas.
- Independence is a modelling assumption. If each replica is down 1% of the time *independently*, all three are down simultaneously with probability 0.01³ = 10⁻⁶. If they share a power feed that fails 1% of the time, all three are down at least 1% of the time, a million times worse.
- Define the **failure domains** (machine, rack, availability zone, region, cloud provider) and place replicas across the ones you need to survive.

### Hardware and software

**Hardware faults.** At scale they are routine, not exceptional:

- Hard disks have an annual failure rate of the order of 1-2% (higher in some fleets), SSDs have different failure modes (uncorrectable read errors, sudden failure), and machines lose power supplies, memory or CPUs. Memory and CPUs occasionally produce silent wrong results (bit flips, faulty cores).
- Arithmetic: with 10,000 disks at a 2% annual failure rate, expect 10,000 × 0.02 = 200 failures per year, about 0.55 per day: someone replaces a disk most days. At 1% it is 100 per year (≈ 0.27/day).
- Mitigations: redundancy (RAID, dual power supplies, replicated storage), and increasingly *software* fault tolerance: designs that tolerate the loss of whole machines or zones, which also enables rolling upgrades (patch one node at a time without downtime). Cloud VMs can disappear with little warning, so cloud systems must assume it.
- Hardware faults are often treated as roughly independent, but correlation exists (a batch of disks from the same production run, a hot rack, a power event).

**Software faults.** These are *systematic*: the same bug is present on every node, so it can cause many nodes to fail at once. Examples: a bug triggered by a particular input or date (for example handling of a leap second); a runaway process that exhausts shared CPU, memory, disk or bandwidth; a dependency that slows down or returns corrupted responses; **cascading failures**, where a fault in one component overloads the next (retry storms); a bad configuration pushed everywhere at once. Mitigations: careful thought about assumptions and interactions; thorough testing; process isolation; allowing processes to crash and restart; measuring, monitoring and alerting; and **staggered (canary) rollouts**, so a bad binary or config hits a small fraction of machines before the rest.

### Operators

Humans design, build and operate systems, and they make mistakes. Configuration changes by operators are a leading cause of outages in many incident studies. Blaming people does not help; systems should make the right thing easy and the wrong thing hard, and the culture should be **blameless postmortems** that look for the systemic causes.

Techniques:

- Design abstractions, APIs and admin interfaces that make mistakes less likely, without being so restrictive that people work around them.
- Decouple the places where mistakes are made from the places where they cause failures: sandbox and staging environments with realistic data.
- Test at all levels: unit, integration, end-to-end, and fault-injection tests.
- Allow **quick and easy recovery**: fast rollback of code and configuration, gradual rollouts, tools to recompute data that was computed wrongly (derived data can be rebuilt).
- Make dangerous operations reversible, scoped and observable; test restores so that the first use of a restore procedure is not during an incident.
- Detailed monitoring (telemetry) to see early warning signs and diagnose problems.

## Scalability

**Scalability** is the term for a system's ability to cope with increased load. "X is scalable" is meaningless on its own; the useful questions are: *if the load grows in a particular way, what are our options for coping?* and *how do we add resources to handle more load?* Evaluate how resource needs change as the workload grows, including key skew and data retention. Scalability is not something to over-engineer early: build for the load you expect over the next order of magnitude, and be prepared to rethink the architecture at each larger one.

### Load variables

First describe the load with **load parameters**, the numbers that matter for your architecture:

- requests per second to each endpoint, the read/write ratio,
- number of simultaneously active users, data volume and its growth rate,
- cache hit rate, and
- the **distribution** of a key quantity, such as followers per account in the feed example.

Feed traffic depends on followers per author and posting rate, not just account count. The mean hides skew: two networks with the same mean of 20 followers per user can need very different architectures if one has accounts with millions of followers. Estimate extreme but realistic keys (the biggest account, the busiest hour, the largest tenant), because they decide the peak work of a push design.

Then describe performance under that load: **if you increase a load parameter and keep resources fixed, how does performance change? How much must resources grow to keep performance unchanged?** A system is *linearly scalable* if doubling resources lets you handle twice the load at the same performance.

### Sharing memory, disk, or nothing

Three classic architectures for adding resources:

- **Shared-memory (vertical scaling, scaling up).** Buy a bigger machine: more CPUs, RAM and disks under one operating system. Simple, no distributed-systems problems, and very capable today. But cost grows faster than linearly (a machine with twice the resources usually costs more than twice as much), bottlenecks (memory bandwidth, lock contention) mean it often cannot handle twice the load, and it is limited to one location and one failure domain.
- **Shared-disk.** Several machines with their own CPUs and RAM share an array of disks over a fast network (NAS/SAN), as in some data warehouses. Capacity can be pooled, but contention and the overhead of locking limit scalability, and the storage array can become the central bottleneck. Cloud-native separation of storage and compute (Chapter 1) is a modern descendant: compute nodes share an object store.
- **Shared-nothing (horizontal scaling, scaling out).** Each node has its own CPU, RAM and disks, and coordination happens in software over an ordinary network. It can scale near-linearly, use commodity hardware, add capacity incrementally, span regions and survive the loss of nodes; it is the basis of most of the book (replication in Chapter 6, sharding in Chapter 7). The price: distributed-systems complexity, data must be partitioned and rebalanced, and cross-node operations are slow or need coordination.

**Elastic** systems add and remove resources automatically as load changes; others are scaled manually by an operator, which is simpler and has fewer operational surprises.

### Choosing a scaling path

- Measure before partitioning: find the actual bottleneck (CPU, disk I/O, network, lock contention, a single hot key).
- Prefer simple incremental options (better indexes, caching, read replicas, a bigger machine) until a bottleneck forces coordination.
- A good principle for scalable designs is to break the system into components that can operate largely independently (shards, services), so each can be scaled separately.
- The architecture of large-scale systems is usually highly specific to the application; there is no generic "magic scaling sauce". A system handling 100,000 requests/s of 1 KB each looks very different from one handling 3 requests per minute of 2 GB each, even though both move about 100 MB/s.
- Re-run load tests after every significant change, because the bottleneck moves.

## Maintainability

Most of the cost of software is in ongoing maintenance (fixing bugs, operating it, adapting to new requirements, paying down technical debt), not initial development. Correctness after the next change matters as much as correctness today. Three design principles:

### Operability

*Make it easy for the operations team to keep the system running smoothly.* Good operability means routine tasks are easy, so people can focus on high-value work. A system should:

- provide visibility into its runtime behaviour (good monitoring and telemetry): expose queue depth, oldest backlog age, replication lag and recovery progress at the service boundary;
- support automation and integrate with standard tools;
- avoid dependency on individual machines (allow taking machines down for maintenance while the system keeps running);
- have good documentation and an easy-to-understand operational model ("if I do X, Y will happen");
- provide good defaults, while letting administrators override them;
- self-heal where appropriate, while giving operators manual control;
- behave predictably, minimising surprises.

### Simplicity

*Make it easy for new engineers to understand the system* by removing as much complexity as possible. Complex systems ("big balls of mud") slow everyone down and increase the risk of bugs, because hidden assumptions and unintended consequences multiply.

- **Essential (inherent) complexity** is part of the problem the users need solved (for example, two customers genuinely trying to book the same seat).
- **Accidental complexity** arises from the implementation, not the problem (for example, two duplicated schedulers that must be kept in agreement, or three slightly different date formats).
- The main tool for removing accidental complexity is **abstraction**: a clean interface that hides implementation details. SQL hides on-disk structures, concurrency and crash recovery; high-level languages hide machine code and registers. Good abstractions can be reused and improve quality everywhere they are used.

### Evolvability

*Make it easy to change the system in the future* as requirements, platforms, regulations and scale change. Evolvability (agility at the level of a whole data system) is closely tied to simplicity: simple, well-abstracted systems are easier to modify.

- Version contracts (APIs, schemas, event formats) and keep old and new versions compatible during rollouts (Chapter 5).
- Plan data migrations and backfills with rollback checkpoints.
- Favour **reversible** changes: a feature flag, a canary deployment or a dual-write that can be turned off limits the cost of wrong assumptions. Irreversible actions (deleting data, a one-way schema migration) deserve extra care.

## Common mistakes / exam traps

- **Reporting the mean instead of percentiles.** The mean is distorted by outliers and describes no actual user's experience.
- **Averaging percentiles** across hosts or time windows. Merge histograms or sketches instead.
- **Confusing latency with response time.** Response time = service time + queueing + network; latency is the waiting part.
- **Measuring only on the server.** Queueing and head-of-line blocking are invisible there.
- **Closed-loop load generators** (waiting for each response) understate queueing: coordinated omission.
- **Ignoring tail amplification.** With fan-out n, P(slow) = 1 − (1 − p)ⁿ, not p; and not n × p either (n × p is only an approximation for small n × p and exceeds 1 for large n).
- **Using p99 on 20 samples.** Tiny samples make high percentiles equal to the maximum.
- **Fault ≠ failure.** A fault is a component deviation; a failure is the whole system missing its service. Fault tolerance prevents faults from becoming failures.
- **Assuming independent faults.** Software bugs and shared infrastructure cause correlated failures that replication does not mask.
- **"Scalable" as a yes/no property.** Always specify which load parameter grows and what resources are added.
- **Using the mean of a skewed distribution** (followers per user) as the only load parameter.
- **Confusing vertical with horizontal scaling**, or claiming shared-nothing is free: it buys scale at the price of distribution.
- **Equating SLO and SLA.** The SLO is the internal target; the SLA is the contract with consequences.
- **Forgetting that pure push makes celebrity posts expensive** and pure pull makes every read expensive; the hybrid is the standard answer.

## Takeaway

State nonfunctional requirements with a workload, percentile, recovery boundary, and versioning plan.

Cheat sheet:

```text
Feed: pull = 1 write/post, F lookups/read | push = F writes/post, 1 read/read | hybrid by follower threshold
Rate per second = per day / 86,400
Response time = service time + queueing + network latency (both ways)
M/M/1 (companion): R = S / (1 − ρ) | Little's law: L = λ × W
Nearest-rank percentile: k = ⌈p/100 × n⌉ on sorted values (state your convention)
Mean ≠ median; never average percentiles; merge histograms/sketches
Tail amplification: P(slow) = 1 − (1 − p)ⁿ; 0.99ⁿ = 0.5 at n ≈ 69
SLI = measurement, SLO = target, SLA = contract; error budget = 1 − SLO
Downtime: 99.9% → 43.2 min/30 days, 8.76 h/year; each nine ÷10
Fault = component misbehaves; failure = system misses its service; tolerate specific faults
Hardware: frequent, roughly independent (N × AFR per year); software: correlated; humans: configs
Load parameters: rates, read/write ratio, data volume, distributions (skew!)
Scale up (shared-memory) | shared-disk | scale out (shared-nothing)
Maintainability: operability, simplicity (remove accidental complexity via abstraction), evolvability
```

## Check yourself

**1. (From the original notes.)** 1,000 users each follow 20 authors; one author has 600 followers. Why is mean degree insufficient?

**Solution.** The mean of 20 hides the skew that drives the peak cost. In a push system each post costs one write per follower, so a post by the 600-follower author costs 600 writes, 30 times the mean; if that author posts frequently, their key dominates write bursts and queue backlogs. Capacity must be planned for the distribution's tail (the largest realistic degree), not its mean.

**2. (Percentiles.)** Ten response times (ms): 30, 22, 25, 400, 28, 26, 24, 90, 27, 23. Compute the mean and the nearest-rank p50, p90 and p99. Which number would you put on a dashboard, and why?

**Solution.** Sorted: 22, 23, 24, 25, 26, 27, 28, 30, 90, 400. Sum = 695, mean = 69.5 ms. p50: k = ⌈5⌉ = 5 → 26 ms. p90: k = ⌈9⌉ = 9 → 90 ms. p99: k = ⌈9.9⌉ = 10 → 400 ms. Show p50 and p90/p99 (with the sample size): the mean of 69.5 ms is pulled up by one outlier and matches no request, while the percentiles show that typical requests take about 26 ms and the tail is very slow. Note that with only 10 samples p99 is simply the maximum.

**3. (Tail amplification.)** A page makes 30 parallel calls, and each call exceeds its p999 latency with probability 0.001, independently. What fraction of page loads include at least one call slower than p999? What per-call probability of being fast would be needed for 99% of page loads to contain no slow call?

**Solution.** 1 − 0.999³⁰ ≈ 0.0296, about 3% of page loads. For 99%: (1 − q)³⁰ = 0.99 → 1 − q = 0.99^(1/30) ≈ 0.999665, so each call may be slow with probability at most q ≈ 0.000335 (roughly 1 in 3,000).

**4. (Feed design.)** In worked example 1 the network has 1,157 posts/s. Suppose 1% of posts come from accounts averaging 5,000,000 followers and the other 99% from accounts averaging 150 followers. Compute timeline inserts per second under pure push, and under a hybrid that does not push celebrity posts. If each of the 17,361 reads/s then merges posts from an average of 5 followed celebrities, how many extra lookups per second does the hybrid add?

**Solution.** Pure push: celebrity part = 0.01 × 1,157.4 × 5,000,000 ≈ 57,870,000 inserts/s; ordinary part = 0.99 × 1,157.4 × 150 ≈ 171,874 inserts/s; total ≈ 58.0 million inserts/s, dominated by 1% of the posts. Hybrid: about 171,874 inserts/s (a reduction of more than 300 times) plus 17,361 × 5 ≈ 86,806 extra lookups/s at read time. The hybrid trades 57.9 million writes/s for about 87 thousand reads/s.

**5. (SLOs.)** A service has an SLO of 99.95% successful requests per 30 days and serves 400 million requests in that window. What is the error budget in requests and in minutes of full outage? After an incident that failed 150,000 requests, how much budget remains?

**Solution.** Budget fraction = 0.0005. In requests: 400,000,000 × 0.0005 = 200,000 failed requests. In time: 0.0005 × 43,200 min = 21.6 minutes of complete outage. After the incident, 200,000 − 150,000 = 50,000 failed requests remain (25% of the budget), so the team should slow risky deployments.

**6. (Queueing.)** A single-threaded server has a mean service time of 4 ms. Using the M/M/1 formula, what is the mean response time at 200 requests/s and at 240 requests/s? At 1,200 requests/s with mean response time 250 ms, how many requests are in the system on average?

**Solution.** ρ = λS. At 200/s: ρ = 200 × 0.004 = 0.8, R = 4 / (1 − 0.8) = 20 ms. At 240/s: ρ = 0.96, R = 4 / 0.04 = 100 ms. A 20% increase in load quintupled response time, because the server is close to saturation. Little's law: L = 1,200 × 0.25 = 300 requests in flight.

**7. (Faults.)** Classify each event as a hardware, software or human fault, say whether it is likely to be correlated across machines, and name a mitigation: (a) a disk dies; (b) a date-handling bug crashes every server at midnight UTC; (c) an operator pushes a config with a typo to all regions; (d) a cluster of 10,000 disks with a 1% annual failure rate. How many disk replacements per day should you expect in (d)?

**Solution.** (a) Hardware, mostly independent; replicate data (RAID or multiple replicas) and replace the disk. (b) Software, perfectly correlated (same code, same trigger); testing, staged rollouts, and keeping a previous version ready to roll back. (c) Human, correlated because it was applied everywhere; config validation, staged rollout region by region, fast rollback. (d) 10,000 × 0.01 = 100 failures per year ÷ 365 ≈ 0.27 per day, roughly two per week: disk replacement is routine, and the system must tolerate it automatically.

**8. (Scaling choice.)** A database runs on a 16-core machine at 85% CPU, and load is growing 30% per year. Compare scaling up and scaling out, and say what you would measure first.

**Solution.** First measure what actually saturates (CPU in query execution, lock contention, disk I/O, a hot table) and which queries cause it; an index or cache may remove the problem. Scaling up (a 64-core machine) keeps the single-node simplicity and buys several years at 30% growth (1.3⁵ ≈ 3.7× in five years), but cost grows faster than linearly, contention may prevent linear speed-up, and it stays one failure domain. Scaling out (read replicas for read-heavy load, sharding for writes) adds capacity incrementally and fault tolerance, at the cost of distribution complexity: rebalancing, cross-shard queries, replication lag. The usual advice is to scale up and optimise until the measured bottleneck or availability requirements force shared-nothing.

**9. (Maintainability.)** For each, say whether it is operability, simplicity or evolvability, and essential or accidental complexity where relevant: (a) a dashboard showing oldest-unprocessed-message age; (b) two cron schedulers that both run the nightly job and must be kept in agreement; (c) schema versions that let old and new app versions run side by side.

**Solution.** (a) Operability: visibility into runtime behaviour, so operators detect backlog before users do. (b) Simplicity: this is accidental complexity, coming from the implementation and not the problem; replace it with one scheduler behind a clear abstraction. (c) Evolvability: compatible schema versions make rolling upgrades and reversible changes possible.

## Paired lab

Calculate a nearest-rank percentile with an explicit input trace. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/02-requirements.py)
- [Rust source](../examples/rust/02-requirements.rs)
