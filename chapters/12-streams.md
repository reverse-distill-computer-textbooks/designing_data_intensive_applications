# 12. Stream Processing

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch12.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After this chapter you should be able to:

- Compare direct messaging, traditional (AMQP/JMS-style) message brokers and log-based brokers, including acknowledgements, redelivery, partitions, offsets, consumer groups, retention and replay.
- Explain why dual writes go wrong, and how change data capture (CDC), the outbox pattern and event sourcing keep derived systems consistent; relate state to an immutable event log.
- Distinguish event time from processing time, explain watermarks and stragglers, and compute tumbling, hopping, sliding and session windows on a list of events.
- Describe stream-stream, stream-table and table-table joins and their state and time-dependence issues.
- Explain how stream processors achieve "exactly-once" (really *effectively-once*) results with microbatching, checkpointing, atomic commit and idempotence.

A **stream** is an unbounded sequence of *events*: small, immutable records that something happened at some time. Unlike batch (Chapter 11), the input never ends, so "sort everything, then reduce" is impossible: results are incremental and the processor must decide *when* it has seen enough to emit.

## Transmitting events
Events describe changes over time. Define order scope, durable identity, and retention before relying on replays.

A *producer* writes an event once; any number of *consumers* process it; related events form a *topic*. Polling a database for new rows gets expensive as frequency rises, hence dedicated notification mechanisms.

### Messaging systems

Queue consumers can acknowledge tasks; crashes before acknowledgment cause redelivery under at-least-once delivery. Broker flow control matters during slow processing.

Two questions classify any messaging system:

1. **Producers faster than consumers?** Drop messages, buffer them (and what when the buffer outgrows memory?), or apply *backpressure* (block the producer, like a pipe or TCP).
2. **Node crashes?** Durability costs disk writes or replication; metrics sampling tolerates loss, payments do not.

**Direct messaging** (no intermediary): UDP multicast for market data, brokerless ZeroMQ, StatsD-style UDP metrics, webhooks. Fast, but the application must handle loss, and messages sent while a consumer is offline are usually gone.

**Message brokers** (RabbitMQ, ActiveMQ, SQS; AMQP or JMS) hold messages in a server, so producers only wait for the broker to accept. Typical semantics:

- Messages are deleted once *acknowledged*: the queue is a short-lived buffer, not storage.
- **Load balancing** delivers each message to *one* consumer (work queue); **fan-out** delivers it to *all* subscriptions; they combine.
- **Redelivery**: if a consumer disconnects before acking, the message goes to another consumer, so delivery is *at-least-once* (processed-but-unacked messages are duplicated).
- **Reordering**: if consumer 2 crashes on m3 and m3 is redelivered to consumer 1, already busy with m4, consumer 1 sees m4 before m3. Avoid load balancing where order matters.

### Durable logs

Partitions retain records independently of individual consumers. Offsets refer to positions, not global event timestamps.

A **log-based broker** (Apache Kafka, Amazon Kinesis Data Streams, Apache Pulsar, Redpanda and similar) combines the durability of a database log with low-latency notification:

- A topic has **partitions**, each an append-only log replicated across brokers (Chapter 6). The producer picks the partition by hashing the key, so one key's events stay in one partition, in order.
- Each message has an increasing **offset** within its partition. Order is per partition only.
- Reading does not delete. A consumer periodically *commits* the offset it has processed up to: one integer per partition instead of per-message acks.
- **Consumer groups**: each partition is assigned to exactly one consumer of the group (partitions are the unit of parallelism; surplus consumers idle); separate groups each read everything (fan-out).
- **Head-of-line blocking**: a slow message stalls its partition, so logs suit high-throughput quick messages; work queues suit expensive independent jobs.
- **Retention** deletes old segments by age or size (or compacts by key), regardless of consumers. A 20 TB disk at 250 MB/s fills in 20×10¹² / 250×10⁶ = 80,000 s ≈ 22.2 h: the furthest a consumer may fall behind.
- **Consumer lag** (latest minus committed offset) is the key health metric; a slow consumer hurts only itself.
- **Replay**: reset the offset (to yesterday, or zero) to reprocess after a bug fix or build a new view; consuming is read-only, like batch over immutable files.

| | AMQP/JMS-style broker | Log-based broker |
|---|---|---|
| After consumption | Deleted on ack | Retained until retention or compaction |
| Unit of parallelism | Individual messages | Partitions |
| Ordering | Can reorder under load balancing | Per partition |
| Progress tracking | Per-message acks | One committed offset per partition |
| Replay | Not possible | Reset the offset |
| Best for | Expensive independent tasks | High-throughput ordered streams, derived data |

#### Worked example 1: partitions, consumer groups and redelivery

```python
import zlib

class Log:
    """A topic with P append-only partitions; consumers track offsets themselves."""
    def __init__(self, P):
        self.parts = [[] for _ in range(P)]
    def append(self, key, value):
        p = zlib.crc32(key.encode()) % len(self.parts)   # same key -> same partition
        self.parts[p].append((key, value))
        return p, len(self.parts[p]) - 1                  # (partition, offset)
    def read(self, p, offset, max_n=100):
        return self.parts[p][offset:offset + max_n]

def assign(partitions, consumers):
    """Each partition goes to exactly one consumer in the group (round robin)."""
    out = {c: [] for c in consumers}
    for i, p in enumerate(partitions):
        out[consumers[i % len(consumers)]].append(p)
    return out

log = Log(3)
for i, user in enumerate(["ann", "bob", "cat", "ann", "dan", "bob", "ann"]):
    print(f"{user}#{i} ->", log.append(user, f"click{i}"))
print("group A, 2 consumers:", assign(range(3), ["a1", "a2"]))
print("group B, 4 consumers:", assign(range(3), ["b1", "b2", "b3", "b4"]))

committed, processed = {0: 0, 1: 0, 2: 0}, []
def poll_and_process(p, crash_before_commit=False):
    batch = log.read(p, committed[p])
    processed.extend(v for _, v in batch)       # side effects happen here
    if not crash_before_commit:
        committed[p] += len(batch)

poll_and_process(0, crash_before_commit=True)   # consumer dies after processing
poll_and_process(0)                             # replacement resumes at old offset
print("partition 0 contents:", log.parts[0])
print("processed (with duplicates):", processed, "committed offset:", committed[0])
```

Output:

```text
ann#0 -> (0, 0)
bob#1 -> (2, 0)
cat#2 -> (1, 0)
ann#3 -> (0, 1)
dan#4 -> (2, 1)
bob#5 -> (2, 2)
ann#6 -> (0, 2)
group A, 2 consumers: {'a1': [0, 2], 'a2': [1]}
group B, 4 consumers: {'b1': [0], 'b2': [1], 'b3': [2], 'b4': []}
partition 0 contents: [('ann', 'click0'), ('ann', 'click3'), ('ann', 'click6')]
processed (with duplicates): ['click0', 'click3', 'click6', 'click0', 'click3', 'click6'] committed offset: 3
```

What to notice: all of ann's events are in partition 0 at offsets 0, 1, 2, so they are consumed in order. Group B has four consumers for three partitions, so `b4` is idle. Committing *after* processing gives at-least-once: the crash between processing and committing makes the replacement reprocess offsets 0–2. Committing *before* processing would give at-most-once (a crash loses those messages instead). Turning this into exactly-once results is the subject of "Recovering from failures".

## Databases and change streams

Use one durable mutation path rather than writing separately to two systems and hoping both succeed.

Applications keep the same data in several forms (OLTP database, cache, search index, warehouse); each derived copy must follow the system of record (see Chapter 13).

### Keeping multiple stores aligned

Commit an authoritative record and outbox row together; relay the outbox asynchronously and reconcile periodically.

**Dual writes**, where application code writes to the database and then to the search index (or cache), fail in two ways:

- **Race.** Client 1 sets item 42 to "red", client 2 to "blue". The database applies red then blue; the index receives blue then red. They now disagree *forever*, with no error raised.
- **Partial failure.** One write succeeds, the other fails or the process crashes between them. Atomicity would need two-phase commit across heterogeneous systems (Chapter 8), rarely available.

The fix is **one ordered source of changes** consumed by every derived system: CDC from the database log, or a **transactional outbox** (insert an `outbox` row in the *same* transaction as the business write; a relay publishes outbox rows to the broker, possibly twice after a crash, so consumers must be idempotent).

### Capturing committed changes

CDC reads committed history from a database. Establish an initial snapshot position and replay forward without skipping the handoff gap.

**Change data capture** turns the database's replication log (PostgreSQL logical decoding, MySQL binlog, MongoDB change streams) into row-level change events, usually published to a log-based broker by a tool such as Debezium. The database is the leader and derived systems are followers (Chapter 6) applying changes in commit order, so the race above cannot occur. CDC is asynchronous, so replication-lag anomalies apply.

**Initial snapshot.** The log rarely goes back forever, so load a consistent snapshot taken at a known log position, then apply changes from exactly that position: no gap, no double application.

**Log compaction** keeps only the latest message per key (a *tombstone*, key with null value, means delete), so a compacted topic is a bounded-size copy of the current table that a new consumer rebuilds from offset 0. `ann=UK, bob=FR, ann=IE, cat=DE, bob=null` compacts to `ann=IE, cat=DE` (tombstones linger briefly so consumers see deletes).

### Event history and current state

A table can be viewed as the latest state computed from changes; source events are not always reversible or retainable forever. Compaction and retention affect possible replays.

**Event sourcing** makes an append-only log of immutable *domain* events ("ItemAddedToCart", not CDC's low-level "UPDATE carts ...") the source of truth. Key ideas:

- **Commands vs events.** A command may be rejected (validation); once accepted it becomes an event, an unchangeable fact. Corrections are new compensating events, as in a ledger.
- **State is a fold**: `state = fold(apply, initial, events)`; a table is a cached *materialized view* of the log (stream–table duality: the table integrates the stream, the stream differentiates the table).
- **Immutability buys** an audit trail, bug recovery by replaying fixed code, information a mutable table destroys (added-then-removed items), and many read models from one log (*CQRS*).
- **Snapshots** of folded state avoid full replays at startup.
- **Limits**: logs grow, and some data *must* be erased (privacy law, Chapter 14): delete log segments, or *crypto-shred* (per-person encryption keys, deleted on request).

#### Worked example 2: folding an event log into state

```python
from collections import Counter

log = [("cart1", "ItemAdded", "mug"), ("cart1", "ItemAdded", "tea"),
       ("cart1", "ItemAdded", "mug"), ("cart1", "ItemRemoved", "tea"),
       ("cart1", "CheckedOut", None)]

def apply(state, event):
    _, kind, item = event
    items, done = state
    if kind == "ItemAdded":   items = items + Counter([item])
    if kind == "ItemRemoved": items = items - Counter([item])
    if kind == "CheckedOut":  done = True
    return items, done

state = (Counter(), False)
for e in log:
    state = apply(state, e)
print("current state:", dict(state[0]), "checked out:", state[1])
print("items ever removed:", [e[2] for e in log if e[1] == "ItemRemoved"])
```

Output: `current state: {'mug': 2} checked out: True` and `items ever removed: ['tea']`. A mutable cart table would hold only `mug: 2`; the log also answers "what did people remove before checkout?", a question nobody planned for when the system was built, by deriving a new view from the same history.

## Processing continuous input

Streaming is incremental state maintenance, not merely faster batch.

A stream processor (Flink, Kafka Streams, Spark Structured Streaming, cloud dataflow services) consumes input streams and produces output streams, database writes or notifications. Operators are like batch operators (map, filter, group, join), but the job never finishes, so sorting the whole input is impossible and state must be kept across events and survive crashes.

### Applications

Use streams for alerting and low-latency projections; batch may still be easier when inputs and outputs are bounded and minutes of lag are acceptable.

- **Complex event processing**: stored patterns ("three failed logins from different countries within 10 minutes") matched against arriving events; queries are stored and data flows past, the reverse of a database.
- **Stream analytics**: rolling aggregates (rate, p99 over 5 minutes, trending items), often with sketches (HyperLogLog, quantile sketches) to bound memory.
- **Materialized views**: keep caches, indexes and aggregates current from a change stream; needs all history (or compaction), not a window.
- **Search on streams**: match each new document against stored queries (alerts for new listings).
- **Event-driven applications**: fraud scoring, monitoring, event-triggered workflows.

### Time and windows

Event time comes from the domain; processing time comes from execution. A watermark estimates progress, and late-event policy determines whether to discard, revise, or redirect delayed events.

**Event time** is when it happened (a timestamp in the event); **processing time** is when the processor sees it. They differ through queueing, network problems, restarts and offline devices (a phone uploading hours later). Processing-time windows are simple but wrong: after a 10-minute outage the backlog looks like a traffic spike that never happened. Event-time windows are correct but raise the question: **when is a window complete?**

- A **straggler** can arrive after its window's result was emitted; you are never *sure* no more will come.
- A **watermark** W asserts "all events with timestamp < W have probably arrived". Common heuristic (*bounded out-of-orderness*): W = max event time seen − delay. A window fires when W passes its end.
- **Late events**: drop (and count them), send to a side output for later correction, or emit an *updated* result (*allowed lateness*). Longer delay: more complete, higher latency.
- **Whose clock?** Log device event time, device send time and server receive time; (receive − send) estimates the device clock's offset (ignoring network delay) to correct event time.

**Window types** (all in event time):

| Window | Definition | Windows per event |
|---|---|---|
| Tumbling | Fixed length, back to back, non-overlapping: [0,10), [10,20), ... | exactly 1 |
| Hopping | Fixed length *size*, starting every *hop* < size, so windows overlap | size/hop |
| Sliding | All events within a fixed distance of each other; one formulation: for each event at t, the window (t − size, t] | varies |
| Session | No fixed length: events of one key closer than a *gap* belong together; a session ends after *gap* of inactivity | 1 per key |

#### Worked example 3: four window types on one event list

```python
from collections import defaultdict

# (event_time_seconds, user) -- listed in ARRIVAL order, not time order
events = [(1, "ann"), (3, "bob"), (4, "ann"), (12, "ann"), (9, "bob"),
          (15, "cat"), (16, "ann"), (31, "bob"), (33, "bob"), (22, "cat")]

def tumbling(evts, size):
    out = defaultdict(int)
    for t, _ in evts:
        out[t // size * size] += 1                # exactly one window per event
    return {(s, s + size): c for s, c in sorted(out.items())}

def hopping(evts, size, hop):
    out = defaultdict(int)
    for t, _ in evts:
        first = (t - size) // hop * hop + hop     # earliest start with start > t - size
        for s in range(max(first, 0), t + 1, hop):
            out[s] += 1                           # size/hop windows per event
    return {(s, s + size): c for s, c in sorted(out.items())}

def sliding(evts, size):
    """For each event, count events in the window (t - size, t] ending at it."""
    ts = sorted(t for t, _ in evts)
    return {t: sum(1 for u in ts if t - size < u <= t) for t in ts}

def sessions(evts, gap):
    by_user = defaultdict(list)
    for t, u in evts:
        by_user[u].append(t)
    out = {}
    for u, ts in sorted(by_user.items()):
        ts.sort(); cur = [ts[0]]; res = []
        for t in ts[1:]:
            if t - cur[-1] <= gap: cur.append(t)
            else: res.append((cur[0], cur[-1], len(cur))); cur = [t]
        res.append((cur[0], cur[-1], len(cur)))
        out[u] = res
    return out

print("tumbling 10:", tumbling(events, 10))
print("hopping 10/5:", hopping(events, 10, 5))
print("sliding 10:", sliding(events, 10))
print("sessions gap 5:", sessions(events, 5))
```

Output:

```text
tumbling 10: {(0, 10): 4, (10, 20): 3, (20, 30): 1, (30, 40): 2}
hopping 10/5: {(0, 10): 4, (5, 15): 2, (10, 20): 3, (15, 25): 3, (20, 30): 1, (25, 35): 2, (30, 40): 2}
sliding 10: {1: 1, 3: 2, 4: 3, 9: 4, 12: 4, 15: 3, 16: 4, 22: 3, 31: 2, 33: 2}
sessions gap 5: {'ann': [(1, 4, 2), (12, 16, 2)], 'bob': [(3, 3, 1), (9, 9, 1), (31, 33, 2)], 'cat': [(15, 15, 1), (22, 22, 1)]}
```

Hand check with the times sorted (1, 3, 4, 9, 12, 15, 16, 22, 31, 33):

- Tumbling: [0,10) holds 1, 3, 4, 9 (4); [10,20) holds 12, 15, 16 (3); [20,30) holds 22 (1); [30,40) holds 31, 33 (2). Total 10 = number of events, as it must be for tumbling windows.
- Hopping (only windows starting at 0 or later are shown): [5,15) holds 9, 12 (2); [15,25) holds 15, 16, 22 (3); [25,35) holds 31, 33 (2). The counts sum to 17 rather than 20 = 10 × 10/5 because the windows [−5,5) containing 1, 3 and 4 are omitted.
- Sliding at t = 22: (12, 22] holds 15, 16, 22 (3); 12 is excluded because the left end is open.
- Sessions: ann at 1, 4, 12, 16 has gaps 3, 8, 4, so the gap of 8 > 5 splits it into [1–4] and [12–16]. bob at 3, 9, 31, 33 has gaps 6, 22, 2, giving three sessions. cat's gap is 7, giving two.

#### Worked example 4: watermarks and late events

Process the same arrivals in arrival order with tumbling windows of 10 and a watermark of (max event time seen) − delay:

```python
from collections import defaultdict

arrivals = [(1, "ann"), (3, "bob"), (4, "ann"), (12, "ann"), (9, "bob"),
            (15, "cat"), (16, "ann"), (31, "bob"), (33, "bob"), (22, "cat")]
SIZE = 10

def run(delay):                              # watermark = max event time seen - delay
    open_w, emitted, late = defaultdict(int), [], []
    max_t = float("-inf")
    for t, u in arrivals:
        start = t // SIZE * SIZE
        if start + SIZE <= max_t - delay:    # its window has already been emitted
            late.append(t); continue
        open_w[start] += 1
        max_t = max(max_t, t)
        wm = max_t - delay
        for s in sorted(open_w):
            if s + SIZE <= wm:               # watermark passed the window end
                emitted.append((s, open_w.pop(s), wm))
    return emitted, late, dict(sorted(open_w.items()))

for d in (5, 2):
    e, l, o = run(d)
    print(f"delay={d}: emitted (start, count, wm)={e} late={l} open={o}")
```

Output:

```text
delay=5: emitted (start, count, wm)=[(0, 4, 10), (10, 3, 26)] late=[] open={20: 1, 30: 2}
delay=2: emitted (start, count, wm)=[(0, 3, 10), (10, 3, 29)] late=[9, 22] open={30: 2}
```

Trace for delay 2: after event 12 arrives the watermark is 12 − 2 = 10, so window [0,10) fires with 3 events (1, 3, 4). Event 9 then arrives, but its window has already fired: it is late. Later, 33 raises the watermark to 31, which is past the end of [20,30), so event 22 is late too. With delay 5, both events are on time and the [0,10) count is the correct 4, but that window fires only once event 15 arrives (watermark 10) instead of event 12. This is the latency/completeness trade-off in miniature. At the end of input, windows [20,30) and [30,40) are still open; a real system flushes them when the source signals end of stream or idle sources advance the watermark.

### Joining streams

Bound the time between related events or specify state retention. A join can miss a valid match if the other side arrives after state expires.

Events arrive on either side at any time, so stream joins are stateful:

- **Stream–stream (window) join**: match related events within a time bound, such as searches and clicks within 60 s for click-through rate. Both sides are buffered by join key for the window (either may arrive first); each arrival probes the other side; a search unmatched at window end yields "not clicked".
- **Stream–table (enrichment) join**: add profile data to each event from a *local copy* of the table kept current by its CDC stream, rather than querying a remote database per event. Like a batch hash join, but the table changes.
- **Table–table join**: both inputs are changelogs and the output is a maintained view. A home-timeline cache joins follows with posts: a new post goes to every follower's timeline, a new follow adds recent posts, unfollows and deletions remove entries.

**Time dependence.** Which profile version applies: the one at event time or at processing time? Joining by processing time makes reprocessing non-deterministic. Warehouses call this a *slowly changing dimension* and version each record (ID or validity interval), joining on the version valid at event time.

#### Worked example 5: enrichment and windowed joins

```python
feed = [("profile", "ann", "UK"), ("click", "ann", "/home"),
        ("profile", "bob", "FR"), ("click", "bob", "/cart"),
        ("profile", "ann", "IE"),           # ann moves: later clicks see IE
        ("click", "ann", "/cart"), ("click", "cat", "/home")]
table = {}
for kind, user, val in feed:
    if kind == "profile":
        table[user] = val                   # local replica fed by CDC
    else:
        print("enriched:", user, val, table.get(user, "unknown"))

searches = [(100, "s1", "u1"), (130, "s2", "u2"), (400, "s3", "u1")]
clicks   = [(150, "u1", "s1"), (300, "u2", "s2"), (410, "u1", "s3"), (470, "u1", "s3")]
WINDOW = 60
by_id = {sid: (t, u) for t, sid, u in searches}
for tc, u, sid in clicks:
    ts, _ = by_id[sid]
    status = "joined" if 0 <= tc - ts <= WINDOW else "outside window"
    print(f"click at {tc} for {sid} (search at {ts}): {status}")
```

Output:

```text
enriched: ann /home UK
enriched: bob /cart FR
enriched: ann /cart IE
enriched: cat /home unknown
click at 150 for s1 (search at 100): joined
click at 300 for s2 (search at 130): outside window
click at 410 for s3 (search at 400): joined
click at 470 for s3 (search at 400): outside window
```

ann's two clicks are enriched with different countries because the table changed between them, which is the time-dependence point. For the searches: 150 − 100 = 50 ≤ 60 joins; 300 − 130 = 170 and 470 − 400 = 70 exceed the window. If the processor discards the state for s3 at 400 + 60 = 460, it can no longer even recognize the click at 470, which illustrates the rule that a join silently misses matches whose partner arrives after its state expired.

### Recovering from failures

Checkpoint offsets and state coherently. Sequence-aware or idempotent sinks handle duplicates across retry boundaries.

A batch task can simply be rerun (Chapter 11). A stream job never finishes, and its output may already be visible. The goal is **exactly-once semantics**, better called *effectively-once*: after failures and retries, the *visible outcome* is the same as if each event had been processed exactly once. Events may physically be processed more than once. Techniques:

- **Microbatching** (Spark Streaming; Structured Streaming's default): cut the stream into small batches (say 1 s) recovered like batch jobs. Batch size trades latency against overhead and implies tumbling processing-time windows.
- **Checkpointing** (Flink): *barriers* injected into the streams trigger a consistent snapshot of all operator state plus input offsets (a Chandy–Lamport variant). After a crash, restore and replay from those offsets: exactly-once *state* inside the processor.
- Output that has left the processor (an email, an external write) cannot be undone by restarting. Two remedies:
  - **Atomic commit** of outputs, state changes and offsets together: Kafka transactions for Kafka-to-Kafka jobs; Flink two-phase-commit sinks for transactional external systems. Being within one system's control keeps this efficient, unlike general distributed transactions.
  - **Idempotence**: applying an output twice equals applying it once. Setting a value is naturally idempotent; increments become so by storing the last applied offset or event ID with the data and skipping older ones. Needs deterministic processing, same replay order, and fencing (Chapter 9) against zombie instances.
- **Rebuilding state**: replicate a local state store via a compacted changelog topic (Kafka Streams, Samza), snapshot it to durable storage (Flink), or rebuild short windows from input.

#### Worked example 6: at-least-once vs effectively-once into a database

```python
import sqlite3

events = [("p0", 0, "ann", 30), ("p0", 1, "bob", 20), ("p0", 2, "ann", 50)]

def make_db():
    db = sqlite3.connect(":memory:")
    db.execute("CREATE TABLE totals(user TEXT PRIMARY KEY, amount INT)")
    db.execute("CREATE TABLE offsets(part TEXT PRIMARY KEY, next INT)")
    return db

def naive(db, batch):                    # sink update and offset commit are separate
    for _, _, u, amt in batch:
        db.execute("INSERT INTO totals VALUES(?, ?) ON CONFLICT(user) "
                   "DO UPDATE SET amount = amount + excluded.amount", (u, amt))
        db.commit()

def transactional(db, batch):            # sink update + offset in ONE transaction
    with db:
        row = db.execute("SELECT next FROM offsets WHERE part='p0'").fetchone()
        nxt = row[0] if row else 0
        for part, off, u, amt in batch:
            if off < nxt:
                continue                 # already applied: skip the replay
            db.execute("INSERT INTO totals VALUES(?, ?) ON CONFLICT(user) "
                       "DO UPDATE SET amount = amount + excluded.amount", (u, amt))
            nxt = off + 1
        db.execute("INSERT OR REPLACE INTO offsets VALUES('p0', ?)", (nxt,))

for name, fn in [("naive", naive), ("transactional", transactional)]:
    db = make_db()
    fn(db, events)        # first attempt applied everything, but the consumer crashed
    fn(db, events)        # before committing to the broker: all 3 are redelivered
    print(name, dict(db.execute("SELECT * FROM totals ORDER BY user")))
```

Output:

```text
naive {'ann': 160, 'bob': 40}
transactional {'ann': 80, 'bob': 20}
```

Check: the correct totals are ann = 30 + 50 = 80 and bob = 20. The naive sink applies the non-idempotent increment twice (160, 40). The transactional sink stores the next offset *in the same database transaction* as the totals, so on replay it skips offsets 0–2. The database, not the broker, is the authority on progress, and the outcome is effectively-once even though delivery was at-least-once.

## Common mistakes and exam traps

- **"Exactly-once delivery."** Networks cannot guarantee it; what systems provide is exactly-once *effect* via idempotence or atomic commit of output, state and offsets.
- **Assuming global order in a partitioned log.** Order holds per partition only; events for one entity must share a key (and partition) to stay ordered.
- **More consumers than partitions** does not add parallelism; the extras are idle.
- **Committing offsets before processing** (at-most-once) or after side effects without idempotence (duplicates).
- **Windowing by processing time** and calling it event-time analytics; a restart backlog looks like a spike.
- **Treating the watermark as a guarantee.** It is a heuristic; you still need a late-event policy.
- **Confusing hopping with sliding windows**, or forgetting that a session window is per key and has no fixed length.
- **Dual writes to a database and an index** "with retries": races still leave them permanently inconsistent.
- **CDC without a consistent snapshot offset**, which leaves a gap or double-applies changes.
- **Stream–table joins by processing time are non-deterministic** under reprocessing.
- **Forgetting that immutable event logs conflict with deletion duties**; plan for crypto-shredding or compaction.

## Takeaway

Define delivery, progress, event time, and late data policy separately from state recovery.

Cheat sheet:

| Topic | Key facts |
|---|---|
| Direct messaging | UDP multicast, ZeroMQ, webhooks: fast, loss-prone |
| AMQP/JMS broker | Delete on ack; load balancing or fan-out; redelivery ⇒ at-least-once and possible reordering |
| Log-based broker | Partitioned append-only logs; offsets; consumer groups (one consumer per partition); retention + replay; lag metric |
| Retention time | disk size ÷ write rate (20 TB ÷ 250 MB/s ≈ 22 h) |
| Dual writes | Race ⇒ permanent divergence; partial failure ⇒ missing data |
| CDC / outbox | One ordered change stream from the DB log; snapshot at a known offset; compaction keeps latest per key, tombstones delete |
| Event sourcing | Immutable domain events; state = fold(events); CQRS; snapshots; crypto-shredding for erasure |
| Time | Event vs processing time; watermark W = max seen − delay; late: drop / side output / update |
| Windows | Tumbling (1 per event), hopping (size/hop per event), sliding (t − size, t], session (gap per key) |
| Joins | Stream–stream (windowed state both sides), stream–table (local CDC-fed copy), table–table (maintained view) |
| Fault tolerance | Microbatching, checkpoints (barriers) + offsets, atomic commit (Kafka transactions), idempotent sinks, fencing |

## Check yourself

Where does an event with timestamp 29 land in fixed windows of width 10? In [20,30), regardless of arrival order; your allowed-lateness policy decides whether it can still update it.

#### Practice problems

**1. Hopping membership.** With hopping windows of size 10 and hop 5 (starts at multiples of 5), which windows contain an event at t = 27? How many windows does each event belong to in general?

**Solution.** A window [s, s + 10) contains 27 when s ≤ 27 < s + 10, that is 17 < s ≤ 27. The multiples of 5 in that range are 20 and 25, so the windows are [20,30) and [25,35). In general an event belongs to size/hop = 10/5 = 2 windows (when size is a multiple of hop).

**2. Sessions.** One user's events occur at minutes 0, 10, 25, 70, 95, 100 and 140. With a session gap of 30 minutes, list the sessions.

**Solution.** The successive gaps are 10, 15, 45, 25, 5 and 40. A gap greater than 30 closes the session: 45 (25 → 70) and 40 (100 → 140). Sessions: [0–25] with 3 events, [70–100] with 3 events, and [140] with 1 event. (Running `sessions()` from worked example 3 with gap 30 gives `[(0, 25, 3), (70, 100, 3), (140, 140, 1)]`.)

**3. Retention arithmetic.** A broker disk holds 20 TB of log and the topic receives 250 MB/s. How long can a consumer be offline without losing data? If it is offline for 24 hours, how much does it miss?

**Solution.** 20×10¹² B ÷ 250×10⁶ B/s = 80,000 s ≈ 22.2 h. After 24 h, its oldest unread 24 − 22.2 ≈ 1.78 h of messages are deleted: 1.78 × 3600 s × 250 MB/s ≈ 1.6 TB missed. Alert on consumer lag measured in time.

**4. Consumer groups.** A topic has 6 partitions. Group A runs 4 consumers, group B runs 8. How are partitions assigned, and how many messages does each group receive in total?

**Solution.** Group A: two consumers get 2 partitions, two get 1 (6 = 2 + 2 + 1 + 1). Group B: six get 1 each, two idle. Each group receives *every* message (groups fan out; consumers within a group share). Using 8 consumers needs at least 8 partitions.

**5. Dual-write race.** Two clients update product 7's price: client 1 to 10, client 2 to 12. The database commits 10 then 12; the search index receives 12 then 10. What does each store show, and how does CDC fix it?

**Solution.** Database 12 (last committed), index 10 (last received): permanently inconsistent, undetected, since both writes "succeeded". With CDC the app writes only to the database and the index applies its change stream in commit order (10, then 12), ending at 12. Order comes from one leader, not racing clients.

**6. Watermark trade-off.** Using the arrival sequence of worked example 4, explain why event 9 is late with delay 2 but not with delay 5, and state two things the system can do with it.

**Solution.** With delay 2, event 12 lifts the watermark to 10, the end of [0,10), which fires with count 3 before 9 arrives. With delay 5 the watermark after 12 is 7, so the window is still open and reaches the correct 4. For the late event: drop and count it, side-output it for batch correction, or (allowed lateness) emit a corrected count of 4 as an update.

**7. Effectively-once.** A consumer adds each payment event's amount to a balance in an external key-value store and commits Kafka offsets every 5 seconds. Why can balances be wrong after a crash? Give two fixes.

**Solution.** Up to 5 seconds of events processed after the last offset commit are redelivered after a crash, and "add amount" is not idempotent, so those amounts are added twice. Fix 1: store the last applied offset (or event ID) per partition in the *same* store and the same atomic write as the balance, skipping events at or below it (worked example 6). Fix 2: use an atomic-commit mechanism (Kafka transactions writing results to a topic, or a two-phase-commit sink). Either way, fence old instances so a zombie consumer cannot write after a newer instance has taken over.

**8. Time-dependent join.** A nightly fraud model is retrained by replaying a year of transactions joined with customer risk tiers from a CDC stream. Why might the replay disagree with what the live system computed, and how do you make it deterministic?

**Solution.** Live processing used the tier current at processing time; a replay that loads today's tiers uses *today's* values, so features differ and may leak future information into training (Chapter 11). Version the table (validity intervals or version IDs) and join each transaction with the version valid at its event time: the slowly-changing-dimension technique.

## Paired lab

Aggregate event-time windows under a monotonic watermark. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/12-streams.py)
- [Rust source](../examples/rust/12-streams.rs)
