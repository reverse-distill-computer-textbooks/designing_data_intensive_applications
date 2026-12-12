# 8. Transactions

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch08.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After working through this chapter you should be able to:

- State precisely what each letter of ACID guarantees and what it does not, and explain why multi-object transactions and safe retries matter.
- Define dirty reads, dirty writes, read skew, lost updates, write skew and phantoms, give a concrete interleaving for each, and say which isolation level prevents which.
- Explain how read committed and snapshot isolation are implemented, and apply MVCC visibility rules to a table of row versions.
- Choose among atomic operations, explicit locks, automatic lost-update detection and compare-and-set, and explain materializing conflicts.
- Compare the three ways of achieving serializability (actual serial execution, two-phase locking, serializable snapshot isolation) on mechanism, performance and failure behaviour.
- Walk through two-phase commit step by step, including coordinator failure and in-doubt transactions, and relate it to XA, database-internal distributed transactions and exactly-once message processing.

## Scope and guarantees
A transaction groups operations under a contract; find the actual database behavior rather than inferring it from its use of the word ACID.

A **transaction** groups several reads and writes into one logical unit: either the whole unit **commits** (all its writes take effect) or it **aborts** (rolls back, and none of them take effect). If it aborts, the application can safely retry. Transactions exist to *simplify the programming model*: the application does not have to reason about every partial-failure state (crash after the first of three writes) or every concurrent interleaving.

Transactions are not free: they cost performance and availability, especially across machines. Some systems (many early NoSQL stores) dropped them; newer distributed databases ("NewSQL", distributed SQL) brought them back. Whether you need them depends on the invariants your application must maintain, so you need to know exactly which guarantees your database provides.

### ACID

Atomicity means grouped changes commit or abort together. Consistency here refers to invariants, isolation controls concurrent observation, and durability specifies persistence after commit within stated failures.

- **Atomicity**: if a fault (process crash, network error, full disk, constraint violation) occurs partway through, the transaction is aborted and all writes made so far are discarded. *Abortability* would be a better name. Atomicity is **not** about concurrency; that is isolation. Implementation: a write-ahead log (undo/redo records) so that recovery can roll incomplete transactions back.
- **Consistency**: certain statements about the data (*invariants*) are always true, e.g. "debits equal credits", "a seat is sold at most once". This is mostly a property of the **application**: the database can enforce some invariants (foreign keys, uniqueness, check constraints) but cannot know your business rules. If a transaction starts from a valid state and its writes preserve validity, the result is valid; atomicity and isolation help, but the application writes the transaction. (The "C" was arguably added to make the acronym work.)
- **Isolation**: concurrently executing transactions do not step on each other. The ideal is **serializability**: the result is as if the transactions had run one at a time, in some order. Many databases default to weaker levels, discussed below.
- **Durability**: once committed, data is not lost, even after a crash. On one node: written to non-volatile storage (with a WAL and `fsync`). In a replicated system: copied to some number of nodes before the commit is acknowledged. Perfect durability does not exist: correlated failures (all replicas in one power domain), `fsync` bugs, SSD firmware faults, silent corruption and lost disks all happen, so durability is about reducing risk (replication plus backups).

"Consistency" is overloaded at least four ways: ACID consistency (invariants), replica consistency / eventual consistency (Chapter 6), consistent hashing (Chapter 7), and linearizability in the CAP theorem (Chapter 10). Systems that do not provide ACID are sometimes labelled **BASE** (basically available, soft state, eventual consistency), which says little beyond "not ACID".

### Single item and multiple items

Atomic increment can prevent one lost update. Transferring between balances needs a contract covering both updates and any relevant reads.

**Single-object writes.** Practically every storage engine makes a write to one object (row, document, key) atomic and isolated: a crash mid-write does not leave half a 20 KB JSON document, and a concurrent reader sees the old or the new value, never a mix. This uses a log for crash recovery and a per-object lock. Some databases add single-object operations such as atomic increment and **compare-and-set** (write only if the current value is still what I read). These are useful, but they are not transactions in the usual sense: a transaction groups operations on *multiple* objects.

**Why multi-object transactions are needed:**

- *Foreign keys and references*: inserting a row that references another must not leave a dangling reference.
- *Denormalized data*: a document model often keeps a counter or summary next to the data it summarizes (e.g. a `messages` table and an `unread_count` per user). Inserting a message and incrementing the count must happen together; otherwise a reader sees a new message with a stale count.
- *Secondary indexes*: a record and its index entries are different objects; without transactional updates a record can appear in one index but not another.
- *Transfers*: debit one account and credit another, with the invariant that the total is unchanged.

These can be implemented without transactions, but error handling becomes much harder.

#### Handling errors and aborts

The point of aborts is that the application can **retry** safely. Retrying is not as simple as it looks:

- **Commit succeeded but the acknowledgement was lost** (network failure): a blind retry executes the transaction twice. Fix: an application-level deduplication / idempotency key stored in the same transaction.
- **Overload**: if the error is due to overload, retrying makes it worse. Use a bounded number of retries with exponential backoff and jitter.
- **Permanent errors** (constraint violation) are pointless to retry; only transient ones (deadlock, serialization failure, temporary network outage, failover) are worth it.
- **Side effects outside the database** (sending an email, charging a card) happen again on retry even if the transaction aborted. Two-phase commit or an outbox pattern is needed to tie them to the commit.
- **Client crash during retry**: whatever was being retried is lost unless it was durably queued.

## Weaker isolation

Isolation is about allowed histories, not whether two clients are allowed to run simultaneously.

Concurrency bugs appear only with unlucky timing and are hard to test for. Serializable isolation would make them impossible, but it costs performance, so many databases default to weaker levels that prevent *some* anomalies. You must know which anomalies remain possible.

### Read committed

Reads exclude uncommitted data; repeated reads may still change. A pair of queries can observe different committed points in time.

Read committed makes two guarantees:

1. **No dirty reads**: a transaction sees only committed data. If T1 has written x but not committed, T2 reading x sees the old value. This matters because (a) a multi-object update would otherwise be seen half-done (a new message but the old unread count), and (b) if T1 aborts, T2 would have seen data that never existed.
2. **No dirty writes**: a transaction overwrites only committed data. If T1 has written x and not committed, T2's write to x waits until T1 commits or aborts. Example of the danger: Alice and Bob buy the same seat at the same moment; buying writes both `seats.owner` and `invoices.recipient`. With dirty writes the seat could end up owned by Bob while the invoice goes to Alice.

(*Read uncommitted* prevents dirty writes but not dirty reads.)

**Implementation.**

- Dirty writes: **row-level write locks**. A transaction acquires the lock before modifying an object and holds it until commit or abort; another writer must wait.
- Dirty reads: taking a read lock as well would make one long write transaction block many readers. Instead, for each object being written the database remembers **both the old committed value and the new uncommitted value**; other transactions read the old value until the writer commits.

**What read committed still allows: read skew (non-repeatable read).** Example: Carol has two accounts, A = 500 and B = 500. A transfer T1 moves 100 from A to B. Carol's read-only transaction T2 runs concurrently:

```text
T2: read B  → 500
T1: A := 400; B := 600; COMMIT
T2: read A  → 400            total seen = 900, but 1000 exists
```

Every value T2 saw was committed, so read committed is satisfied, but T2 saw the database at two different points in time. Re-reading would give 1000, so this is only a transient anomaly for Carol, but it is unacceptable for **backups** (a restored backup would permanently contain the inconsistency), **analytic queries** and **integrity checks**, which read large parts of the database over a long time.

### Snapshot reads

MVCC supplies a common snapshot within the defined transaction scope. Snapshot isolation prevents some conflicts but can still permit distinct-row write skew.

**Snapshot isolation (SI)**: each transaction reads from a **consistent snapshot**, i.e. it sees all data committed at the moment it started, and nothing committed afterwards, for its entire duration. Key principle: *readers never block writers, and writers never block readers*. Writes still take write locks (to prevent dirty writes).

**Multi-version concurrency control (MVCC).** Because several transactions may need to see the database at different points in time, the database keeps several committed versions of each object. Read committed can use MVCC too, taking a fresh snapshot per *statement*; snapshot isolation uses one snapshot per *transaction*.

A common implementation (PostgreSQL works this way, calling the fields `xmin` and `xmax`):

- Each transaction gets a unique, increasing transaction ID (txid) when it starts.
- Every row version records `created_by` (the txid that inserted it) and `deleted_by` (the txid that deleted it, initially empty).
- An **update** is a delete plus an insert: the old version gets `deleted_by = my txid` and a new version is created with `created_by = my txid`.
- Deleted versions are physically removed later by garbage collection (PostgreSQL's VACUUM) once no transaction can still see them.

#### Visibility rules

When transaction T reads, it applies these rules (T records, at its start, the set of transactions then in progress):

1. Writes by transactions that were **in progress when T started** are ignored, even if they commit later.
2. Writes by **aborted** transactions are ignored.
3. Writes by transactions with a **later txid** (started after T) are ignored, committed or not.
4. All other writes (committed, and committed before T started) are visible. T always sees its own writes.

So a row version is visible to T if and only if:

- its `created_by` transaction is visible to T (by the rules above), **and**
- its `deleted_by` is empty, **or** the deleting transaction is *not* visible to T.

Worked application (checked with a short script): transaction T13 starts while T12 is in progress; T3 and T9 committed long ago; T11 aborted; T14 started after T13 and committed; T12 commits while T13 is still running.

| Row | Version | created_by | deleted_by | Visible to T13? | Why |
|---|---|---|---|---|---|
| alice | 500 | 3 | 12 | **yes** | creator 3 visible; deleter 12 was in progress at T13's start (rule 1) |
| alice | 400 | 12 | – | no | creator 12 in progress at start (rule 1), even after it commits |
| bob | 500 | 3 | 11 | **yes** | deleter 11 aborted (rule 2) |
| bob | 600 | 11 | – | no | creator aborted |
| carol | 300 | 3 | 14 | **yes** | deleter 14 has a later txid (rule 3) |
| carol | 350 | 14 | – | no | creator has a later txid |
| dave | 250 | 9 | – | **yes** | creator committed before start, never deleted |

T13 sees alice = 500, bob = 500, carol = 300, dave = 250, and keeps seeing exactly these values for its whole life: a consistent snapshot.

#### Indexes under MVCC

- **Index points to all versions**: an index entry may lead to several versions of a row; the query filters out versions invisible to it, and garbage collection removes index entries for versions it deletes. (PostgreSQL has optimizations that avoid new index entries when an update keeps the row on the same page.)
- **Append-only / copy-on-write B-trees** (used by CouchDB, LMDB, Datomic): an update never overwrites a page; it copies the modified page and every ancestor up to a new root. Each root is a consistent snapshot of the whole tree as of one commit, so a read-only transaction simply uses the root that was current when it started. Old pages need compaction or garbage collection.

#### Naming confusion

The SQL standard's isolation levels were defined before snapshot isolation was widely known, so names vary: PostgreSQL calls SI **repeatable read**; MySQL InnoDB's **repeatable read** is snapshot-based but weaker (it does not detect lost updates); Oracle calls SI **serializable** even though it is not; SQL Server offers a level actually called snapshot. Always check what a level really prevents.

### Lost updates

Reading 5 twice and writing 6 twice loses an increment. Use atomic arithmetic, a compare-and-swap, or locking and retries as appropriate.

A **lost update** happens when two transactions each do a **read-modify-write cycle** on the same object concurrently, and one overwrites the other's change without incorporating it:

```text
counter = 5
T1: read counter → 5
T2: read counter → 5
T1: write counter = 6; COMMIT
T2: write counter = 6; COMMIT     final 6, but two increments → should be 7
```

Typical cases: incrementing counters or balances, editing a JSON document (read, parse, modify, write back), two users editing the same wiki page. Read committed does not prevent it (both writes are of committed data, one after the other). Remedies:

1. **Atomic write operations**: let the database do the read-modify-write under an exclusive lock or on a single thread: `UPDATE counters SET value = value + 1 WHERE key = 'likes'`. Best when the change can be expressed this way. ORMs that read an object, modify a field and save it bypass this by accident.
2. **Explicit locking**: `SELECT ... FOR UPDATE` locks the rows returned, so any other transaction trying to read-for-update them waits until the first commits. Needed when the logic cannot be expressed in one statement (e.g. a game move validated by application code). Easy to forget a lock somewhere.
3. **Automatic lost-update detection**: run transactions in parallel; if the database detects that a concurrent transaction already committed a write to an object this transaction is about to write, it aborts this one, which must retry. PostgreSQL's repeatable read, Oracle's serializable and SQL Server's snapshot level do this; MySQL InnoDB's repeatable read does not. Attractive because the application cannot forget it. This is the "first committer wins" check in the simulation below.
4. **Compare-and-set (CAS)**: update only if the value has not changed since you read it: `UPDATE pages SET content = 'new' WHERE id = 7 AND content = 'old'` (or better, `AND version = 41`, then `version = 42`). If zero rows are updated, re-read and retry. Caveat: if the `WHERE` clause is evaluated against an old snapshot, the check may succeed incorrectly; check how your database evaluates it.
5. **Conflict resolution in replicated systems**: with multi-leader or leaderless replication there is no single copy to lock or CAS, so concurrent writes are allowed to create **siblings** (conflicting versions) that application code or a merge function resolves later. Commutative operations (increments, set additions; CRDTs) merge safely. **Last write wins**, the default in many such systems, silently loses updates.

### Predicate anomalies

Two workers read that both are on duty, then each marks a different worker off. Both writes may commit under snapshot isolation; locking existing rows alone may not prevent new matching rows (phantoms).

#### Write skew: the on-call doctors

A hospital requires at least one doctor on call per shift. Ana and Ben are both on call for shift 1, both feel unwell, and each clicks "go off call" at nearly the same moment. The application runs, in one transaction:

```sql
BEGIN;
SELECT count(*) FROM doctors WHERE on_call AND shift = 1;     -- check
-- if count >= 2 then
UPDATE doctors SET on_call = false WHERE name = :me AND shift = 1;
COMMIT;
```

Concrete interleaving under snapshot isolation:

```text
T1 (Ana): BEGIN; count on-call → 2   (snapshot: Ana ✓, Ben ✓)
T2 (Ben): BEGIN; count on-call → 2   (snapshot: Ana ✓, Ben ✓)
T1:       UPDATE Ana → off; COMMIT    (writes row "Ana")
T2:       UPDATE Ben → off; COMMIT    (writes row "Ben")
Result: nobody on call. Invariant broken.
```

The two transactions wrote **different rows**, so there was no dirty write and no lost update, and the write-write conflict check of SI does not fire. This anomaly is **write skew**: two transactions read the same objects, then each updates *some* of them, and the combination violates an invariant that each one alone would have preserved. (A lost update is the special case where both update the same object.)

The general pattern:

1. A `SELECT` checks a condition (at least two doctors on call; no booking overlaps this room and time; username not taken; balance stays non-negative).
2. The application decides based on the result.
3. It writes (`INSERT`, `UPDATE` or `DELETE`), and **the write changes the result of the step-1 query**: re-running the check after the commit would give a different answer.

Other examples: two bookings of the same meeting room for overlapping times, two users claiming the same username at once, spending the same balance twice in a game or payment system, two players moving pieces to the same square.

Fixes: true serializable isolation is best. Otherwise, if the rows being checked already exist, lock them explicitly: `SELECT ... FROM doctors WHERE on_call AND shift = 1 FOR UPDATE` makes T2 wait for T1, after which T2 must re-check the count against current data (as it does at read committed or with locking reads), so Ben finds only one doctor on call and stays on. Some invariants can be expressed as constraints (uniqueness for usernames); multi-row invariants usually cannot (without triggers or materialized views).

#### Phantoms

In the meeting-room case, the check is "no booking overlaps room 4 from 12:00–13:00", and the write is an `INSERT` of a new booking. `SELECT ... FOR UPDATE` cannot help: there are **no rows to lock** when the check finds nothing. A **phantom** is a write in one transaction that changes the result of a search query in another transaction. Snapshot isolation prevents phantoms in *read-only* queries (the snapshot does not change), but not phantoms that cause write skew.

#### Materializing conflicts

If phantoms arise because there is nothing to lock, create something: a table of lock objects, e.g. one row per (room, 15-minute slot) for the next six months. A booking transaction first locks (`SELECT ... FOR UPDATE`) the slot rows for its time range, then checks for overlaps and inserts. The conflict is now on concrete rows, and ordinary locking serializes it. Drawbacks: hard and error-prone, and it leaks a concurrency mechanism into the data model. A last resort; serializable isolation is preferable.

## Serializability

The committed outcome must match some serial transaction order. Strict serializability adds real-time order of nonoverlapping transactions.

**Serializable isolation** guarantees that even though transactions may run in parallel, the result is the same as if they had executed one at a time, **in some order**. It prevents every race condition above, including write skew and phantoms. Note that the order need not match real time: if T1 commits before T2 starts, a merely serializable database may still behave as if T2 ran first (e.g. T2 reads stale data). **Strict serializability** (serializability plus linearizability, Chapter 10) forbids that.

Three implementation families: actual serial execution, two-phase locking, and serializable snapshot isolation.

### Serial execution

One execution lane makes ordering clear and reduces coordination overhead for short preplanned work. Slow calls or cross-partition transactions can make it unsuitable.

The simplest approach: execute transactions **one at a time, on a single thread**. Then there is no concurrency to control. This became practical around the late 2000s (VoltDB / H-Store, Redis, Datomic) because:

- RAM became cheap enough to keep the whole active dataset in memory, so a transaction never waits for disk.
- OLTP transactions are usually short and touch few rows; long analytic queries can run on a consistent snapshot outside the serial loop.

A single thread can even be faster than a concurrent system, since it avoids lock overhead, but throughput is limited to one CPU core.

**Stored procedures.** Interactive transactions (application sends a query, waits, thinks, sends the next) would leave the single thread idle during network round trips. So serial systems require the whole transaction to be submitted in advance as a **stored procedure**: code with all its parameters that runs entirely inside the database. Historical complaints about stored procedures (vendor-specific languages, hard to debug, test and version, a badly written one can hurt the whole database) are partly addressed by using general-purpose languages (Java or Groovy in VoltDB, Lua in Redis). Stored procedures also allow **deterministic replication**: instead of shipping writes, each replica runs the same procedure in the same order, which requires the procedure to be deterministic (careful with the current time and random numbers).

**Partitioning.** To use more cores and machines, partition the data so that each transaction touches one partition, and give each partition its own single thread. Throughput then scales roughly linearly with the number of cores. A **cross-partition** transaction needs coordination across all the partitions it touches (locking them in step), and is far slower. So this only works if the data and transactions partition cleanly; data with multiple secondary indexes often does not.

**Constraints summary**: transactions short and fast (one slow transaction stalls everything); active data fits in memory (anti-caching can move rarely used data to disk and abort/restart a transaction that touches it); write throughput low enough for one core per partition; cross-partition transactions rare.

### Two-phase locking

Hold locks according to a growing/shrinking discipline. To cover predicates, lock ranges or use an equivalent mechanism; detect deadlocks.

For about 30 years, **two-phase locking (2PL)** was essentially the only widely used serializability algorithm. (Do not confuse it with two-phase *commit*.) Where read committed's locks only stop writers from overwriting each other, 2PL also makes **writers block readers and readers block writers**.

**Lock modes.** Each object has a lock that can be held in **shared** (S) mode by many readers or in **exclusive** (X) mode by one writer:

| Requested ↓ / held → | none | S (by another txn) | X (by another txn) |
|---|---|---|---|
| S | grant | grant | wait |
| X | grant | wait | wait |

**Rules.**

1. To read an object, acquire its lock in S mode.
2. To write an object, acquire its lock in X mode.
3. A transaction that read and then wants to write upgrades S → X (waiting for other S holders).
4. Locks are held **until the transaction commits or aborts**.

"Two-phase" means a *growing* phase (locks acquired) followed by a *shrinking* phase (locks released, all at the end). Releasing all locks only at commit (strict 2PL) also prevents other transactions from seeing uncommitted data.

**Deadlocks.** With many locks held for long, cycles of waiting arise. The database detects a cycle in the waits-for graph (or uses timeouts) and aborts one victim, which the application retries. Example:

```text
T1: read A    → S(A) granted
T2: read B    → S(B) granted
T1: write B   → needs X(B); T2 holds S(B) → T1 waits for T2
T2: write A   → needs X(A); T1 holds S(A) → T2 waits for T1
waits-for graph: T1 → T2 → T1  (cycle) → abort T2, T1 proceeds
```

**Performance.** Throughput and especially response times are much worse than under weak isolation: lock bookkeeping overhead, reduced concurrency, unpredictable waits (one slow transaction holding locks can stall many), and work wasted by deadlock aborts. Latency at high percentiles can be very poor.

**Predicate locks.** To prevent phantoms, 2PL needs locks on *conditions*, not just existing rows. A **predicate lock** covers all objects matching a search condition, including ones that do not exist yet, e.g. `room_id = 4 AND end_time > '12:00' AND start_time < '13:00'`. A reader takes a shared predicate lock on its query's condition; any transaction inserting, updating or deleting an object that matches must wait for it (and vice versa). Checking every write against every active predicate is expensive.

**Index-range (next-key) locks.** The practical approximation: lock a **broader** range that is cheap to check, using an index. If there is an index on `room_id`, lock the index entry range for `room_id = 4` (all bookings of room 4, at any time); with an index on time, lock the time range instead. Any insert of an overlapping booking must touch that index range and therefore waits. This locks more than necessary but is cheap. Without a suitable index, the database falls back to a shared lock on the whole table.

Applied to the doctors: with a predicate (or index-range) lock on `on_call AND shift = 1`, both T1 and T2 take S locks on the predicate; T1's update of Ana's row needs X on a matching row and waits for T2; T2's update of Ben's row waits for T1: deadlock. One is aborted and, on retry, sees only one doctor on call and does not go off call. The invariant holds.

### Serializable snapshots

Track relevant read/write dependencies and abort cases that could produce a nonserializable history. Clients must retry the whole transaction.

**Serializable snapshot isolation (SSI)**, first described in 2008, provides full serializability with only a small penalty over snapshot isolation. It is used in PostgreSQL's `SERIALIZABLE` level (since version 9.1) and, in related optimistic forms, in several distributed databases.

**Pessimistic vs optimistic.** 2PL is *pessimistic*: if anything might go wrong, wait. Serial execution is pessimistic to the extreme. SSI is *optimistic*: let transactions proceed without blocking, and at commit time check whether anything bad happened; if so, abort and retry. Optimism works well when contention is low and spare capacity exists; under high contention many transactions abort and retries add load.

**The key idea: decisions based on an outdated premise.** In write skew, a transaction reads (the premise: "2 doctors on call"), then writes based on it. By the time it commits, the premise may no longer be true. SSI detects when a transaction may have acted on an outdated premise, in two cases:

1. **Detecting stale MVCC reads (reads that ignored an uncommitted write).** When T reads a version under its snapshot, the database notes if it ignored a newer write by a transaction that was still uncommitted. At T's **commit**, it checks whether any of those ignored writes have since committed; if so, T's premise may be outdated, and T is aborted. Why wait until commit instead of aborting immediately at the read? T might be read-only (no write skew possible), or the other transaction might still abort, so waiting avoids unnecessary aborts.
2. **Detecting writes that affect prior reads (the write happens after the read).** The database records which transactions have read which data, at the granularity of index ranges or table (like index-range locks, but these "SIREAD locks" do not block anyone; they act as tripwires). When a transaction writes, it checks the index for recent readers of that data and notifies them that what they read may be out of date. Whichever transaction commits first succeeds; the other, on committing, learns that a conflicting write committed and is aborted.

**Performance trade-offs.** Granularity of tracking: precise tracking means fewer unnecessary aborts but more bookkeeping, and the implementation may tolerate some imprecision (abort more often than strictly necessary). Unlike 2PL, readers never wait for writers and vice versa, giving more predictable latency; read-only queries on a snapshot need no locks. Unlike serial execution, SSI is not limited to one core and can be distributed. The abort rate is sensitive to long read-write transactions (they are more likely to conflict), so SSI wants short read-write transactions; long read-only transactions are fine.

## Cross-node atomicity

All participants need a durable decision plus rules for recovering uncertainty.

On one node, atomicity hinges on the order of disk writes: the transaction is committed at the instant its **commit record** is durably written to the log; a crash before that means abort, after it means commit. With several nodes (a transaction touching several shards, or a global secondary index), sending "commit" to each and letting each commit independently fails: some may commit while others abort (constraint violation, crash, lost message), and a node cannot un-commit once others have read the data. All nodes must reach the same decision.

### Two-phase commit

Participants durably prepare before voting yes; afterward they must learn commit or abort. A prepared participant can block on coordinator outage without an independently available decision.

**Two-phase commit (2PC)** achieves atomic commit across nodes using a **coordinator** (transaction manager; often a library in the application process, or a separate service) and **participants** (the database nodes). Step by step:

1. The application requests a globally unique **transaction ID** from the coordinator.
2. The application begins a single-node transaction on each participant, tagged with the global ID, and does reads and writes as usual. If anything fails here, the coordinator or any participant can abort.
3. When the application is ready, the coordinator sends **prepare** to every participant.
4. Each participant makes sure it can definitely commit under all circumstances: writes all the transaction's data to disk, checks constraints and conflicts. If it answers **yes**, it **promises** to commit if later told to, even after a crash; it gives up the right to abort. Otherwise it answers no.
5. The coordinator collects the votes and decides: **commit only if all voted yes**, else abort. It writes the decision to its own durable log. This write is the **commit point**.
6. The coordinator sends commit (or abort) to every participant. If a request fails or times out, it **retries forever** until it succeeds; a participant that crashed recovers, finds the transaction prepared, and must commit when told.

The protocol works because of two "points of no return": a participant's yes vote (it can no longer abort unilaterally) and the coordinator's logged decision (it can no longer change its mind).

**Coordinator failure and in-doubt transactions.**

- If the coordinator fails *before* sending prepare, a participant can safely abort.
- If a participant has voted yes and the coordinator then crashes, the participant is **in doubt** (uncertain): it cannot commit (others might have voted no) and cannot abort (the coordinator might have decided to commit and told others). It must **wait for the coordinator to recover**, holding the transaction's **row locks** all the while, so other transactions touching those rows block too.
- On recovery, the coordinator reads its log: transactions with a commit record are committed; those without are aborted. If the coordinator's log is lost, the in-doubt transactions are stuck until an administrator decides manually. Many implementations offer **heuristic decisions**: a participant unilaterally commits or aborts an in-doubt transaction, which violates atomicity and is meant only for emergencies.

Hence 2PC is a **blocking** atomic commit protocol. **Three-phase commit (3PC)** is non-blocking only under assumptions of bounded network delay and bounded response times, which real networks do not provide (Chapter 9), so it is rarely used. The real fix is to make the coordinator itself fault-tolerant by replicating its decision with consensus (Chapter 10).

Timeline example (coordinator crash):

```text
C → P1, P2: PREPARE
P1 → C: YES (durable)        P2 → C: YES (durable)
C: writes COMMIT to log; sends COMMIT to P1 → P1 commits, releases locks
C crashes before sending COMMIT to P2
P2: in doubt, holds locks, cannot decide alone (P1 already committed!)
C restarts, reads COMMIT from its log, resends COMMIT to P2 → P2 commits
```

### Different systems

Distributed transactions require compatible prepare/commit protocols. Where unavailable, use an outbox or explicit compensations and document externally observable intermediate states.

There are two kinds of distributed transactions: **database-internal** ones (all nodes run the same software; next section) and **heterogeneous** ones, where participants are different technologies (two databases from different vendors, or a database and a message broker).

**XA (eXtended Architecture)**, an X/Open standard from 1991, is the common interface for heterogeneous 2PC, supported by many relational databases and message brokers. It is a C API (`xa_start`, `xa_end`, `xa_prepare`, `xa_commit`, `xa_rollback`, `xa_recover`), with bindings such as Java's JTA. The coordinator is a library loaded into the application process that tracks participants and keeps its log on the application server's local disk.

Problems with XA-style transactions:

- If the coordinator is not replicated, it is a **single point of failure**, and its log becomes critical state on an application server that was supposed to be stateless.
- Locks held by in-doubt transactions block other work; **orphaned** in-doubt transactions (coordinator log lost) need manual resolution.
- XA is a **lowest common denominator**: it cannot detect deadlocks across systems and does not work with SSI, which would need a protocol to share conflict information.
- 2PC needs *all* participants to respond, so it **amplifies failures**: any one participant's outage blocks the whole transaction.
- Many modern systems (cloud services, many brokers) do not support it.

Alternatives: the **transactional outbox** (write the event into an outbox table in the same local transaction as the state change; a relay later publishes it, at least once, with consumers deduplicating), **change data capture**, and **sagas** with explicit compensating actions, accepting that intermediate states are externally visible.

### Within one database

An engine can combine replicated decisions with multiple shards. This improves decision availability but does not eliminate cross-shard round trips.

Distributed databases such as Google Spanner, CockroachDB, TiDB, YugabyteDB, FoundationDB and VoltDB run atomic commit across their own shards. Because they control both sides, they can avoid XA's limitations:

- The coordinator and each participant shard are **replicated with consensus** (Paxos or Raft groups), so the decision survives the failure of any single machine and the "coordinator crashed, participants stuck" scenario becomes very unlikely: a new leader of the coordinator's group knows the decision.
- They can integrate the commit protocol with their concurrency control (detect deadlocks across shards, implement SSI or timestamp-based serializability).
- Some store the transaction's status in a record of its own (as in Google's Percolator design), so any node can resolve another transaction's in-doubt writes.

Distributed transactions still cost **extra network round trips** and latency compared with single-shard ones, which is why good shard keys (Chapter 7) keep most transactions on one shard.

### Message effects

Committing state and an input position together prevents double application within that scope. External effects still need an idempotency or reconciliation boundary.

**Exactly-once message processing.** A consumer takes a message from a queue and writes results to a database. Without coordination, a crash after the database write but before acknowledging the message causes redelivery and a second application. Options:

- **Atomic commit of both**: commit the database writes and the message acknowledgement in one distributed transaction (requires both to support the same 2PC protocol, e.g. XA). If either fails, both abort; the message is redelivered and processed again from scratch, and because the earlier attempt's effects were rolled back, the net effect is exactly once.
- **Same-system atomicity**: store the consumer's input position (offset) or the message ID in the *same database transaction* as the results. On restart, resume from the stored offset; a redelivered message whose ID is already recorded is skipped (idempotence). Log-based brokers with transactional producers (e.g. Kafka's transactions) apply this idea within the broker.
- **Effects outside the transaction** (sending an email, calling a payment API) are not rolled back by an abort, so they need idempotency keys or reconciliation, or they must be emitted only after commit via an outbox.

## Worked examples

### Worked example 1: anomalies in a runnable MVCC simulation

The script below is a teaching-size MVCC engine. Each row keeps a list of versions `[value, created_by, deleted_by]`, `sees()` implements the four visibility rules, and `commit()` has three modes:

- `SI-nocheck`: plain snapshot isolation with no conflict checks (like a database that does not detect lost updates).
- `SI`: adds the **first-committer-wins** check: abort if a concurrent, already-committed transaction wrote a key I also wrote.
- `SSI`: also aborts if a concurrent, already-committed transaction wrote a key I **read**, i.e. my premise is stale. (This is a deliberately conservative simplification of SSI: real implementations such as PostgreSQL abort only when they find a "dangerous structure" of two consecutive read-write conflicts, so they abort less often.)

```python
class Abort(Exception):
    pass

class DB:
    def __init__(self, mode):
        self.mode = mode            # "SI-nocheck", "SI", or "SSI"
        self.rows = {}              # key -> list of [value, created_by, deleted_by]
        self.last_txid = 0
        self.active, self.committed = set(), set()
        self.writes_of = {}         # committed txid -> set of keys written

    def begin(self):
        return Txn(self)

class Txn:
    def __init__(self, db):
        db.last_txid += 1
        self.db, self.id = db, db.last_txid
        self.snapshot_active = set(db.active)    # in progress when we started
        db.active.add(self.id)
        self.reads, self.writes = set(), set()

    def sees(self, txid):
        """MVCC visibility of the effects of transaction txid."""
        if txid is None:     return False
        if txid == self.id:  return True
        return (txid in self.db.committed and txid < self.id
                and txid not in self.snapshot_active)

    def read(self, key):
        self.reads.add(key)
        for value, created, deleted in reversed(self.db.rows.get(key, [])):
            if self.sees(created) and not self.sees(deleted):
                return value
        return None

    def write(self, key, value):
        self.writes.add(key)
        for version in self.db.rows.get(key, []):
            if self.sees(version[1]) and version[2] is None:
                version[2] = self.id                 # mark old version deleted
        self.db.rows.setdefault(key, []).append([value, self.id, None])

    def concurrent_committed_writes(self):
        """Keys written by transactions that committed but are invisible to us."""
        out = set()
        for t, keys in self.db.writes_of.items():
            if not self.sees(t):
                out |= keys
        return out

    def commit(self):
        other = self.concurrent_committed_writes()
        if self.db.mode in ("SI", "SSI") and self.writes & other:
            self._abort(f"write-write conflict on {sorted(self.writes & other)}")
        if self.db.mode == "SSI" and self.reads & other:
            self._abort(f"stale read of {sorted(self.reads & other)}")
        self.db.active.discard(self.id)
        self.db.committed.add(self.id)
        self.db.writes_of[self.id] = set(self.writes)

    def _abort(self, why):
        for key in self.writes:                 # undo: drop our versions, un-delete
            vs = self.db.rows[key]
            vs[:] = [v for v in vs if v[1] != self.id]
            for v in vs:
                if v[2] == self.id:
                    v[2] = None
        self.db.active.discard(self.id)
        raise Abort(f"T{self.id} aborted: {why}")

def race(mode, initial, step, show):
    db = DB(mode)
    t0 = db.begin()
    for k, v in initial.items():
        t0.write(k, v)
    t0.commit()
    a, b = db.begin(), db.begin()          # two concurrent transactions
    step(a, "ana"); step(b, "ben")         # neither has committed yet
    log = []
    for t in (a, b):
        try: t.commit(); log.append(f"T{t.id} commit")
        except Abort as e: log.append(str(e))
    print(f"[{mode:10}] {'; '.join(log)}; {show(db.begin())}")

def increment(t, _):
    t.write("counter", t.read("counter") + 1)

def go_off_call(t, me):
    if sum(bool(t.read(k)) for k in ("oncall:ana", "oncall:ben")) >= 2:
        t.write(f"oncall:{me}", False)   # "someone else is still on call"

for mode in ("SI-nocheck", "SI", "SSI"):
    race(mode, {"counter": 5}, increment,
         lambda r: f"counter = {r.read('counter')}")
    race(mode, {"oncall:ana": True, "oncall:ben": True}, go_off_call,
         lambda r: f"on call = {[k for k in ('oncall:ana', 'oncall:ben') if r.read(k)]}")
```

Output:

```text
[SI-nocheck] T2 commit; T3 commit; counter = 6
[SI-nocheck] T2 commit; T3 commit; on call = []
[SI        ] T2 commit; T3 aborted: write-write conflict on ['counter']; counter = 6
[SI        ] T2 commit; T3 commit; on call = []
[SSI       ] T2 commit; T3 aborted: write-write conflict on ['counter']; counter = 6
[SSI       ] T2 commit; T3 aborted: stale read of ['oncall:ana']; on call = ['oncall:ben']
```

(T1 loads the initial data in each run, so the concurrent transactions are T2 and T3. Rows alternate: lost update, then write skew.) Reading the rows:

- **SI-nocheck, lost update**: both read 5 and both wrote 6; two increments, final 6. One update was lost silently.
- **SI, lost update**: T3's commit sees that T2, concurrent and invisible to T3's snapshot, already committed a write to `counter`, so T3 aborts. The counter is 6 *and* the application knows T3 failed, so it retries T3, which then reads 6 and writes 7. No update is lost.
- **SI, write skew**: T2 wrote `oncall:ana` and T3 wrote `oncall:ben`. The write sets are disjoint, so first-committer-wins does not fire, and nobody is left on call. Snapshot isolation does not prevent write skew.
- **SSI, write skew**: at T3's commit, a concurrent committed transaction (T2) wrote `oncall:ana`, which T3 read when counting. T3's premise ("2 on call") is stale, so T3 aborts. On retry it would count 1 and not go off call. Ben stays on call.

### Worked example 2: SQLite refuses the write skew

SQLite allows only one writer at a time and gives each read transaction a stable snapshot (in WAL mode). The result is serializable behaviour, which this script demonstrates for the on-call scenario (Python 3 standard library; tested with SQLite 3.45):

```python
import sqlite3, os, tempfile
path = os.path.join(tempfile.mkdtemp(), "oncall.db")
setup = sqlite3.connect(path)
setup.execute("PRAGMA journal_mode=WAL")
setup.execute("CREATE TABLE doctors(name TEXT PRIMARY KEY, on_call INTEGER)")
setup.executemany("INSERT INTO doctors VALUES (?, 1)", [("ana",), ("ben",)])
setup.commit(); setup.close()

t1 = sqlite3.connect(path, timeout=0, isolation_level=None)
t2 = sqlite3.connect(path, timeout=0, isolation_level=None)
count = "SELECT count(*) FROM doctors WHERE on_call = 1"
t1.execute("BEGIN"); t2.execute("BEGIN")
print("T1 sees", t1.execute(count).fetchone()[0], "on call")
print("T2 sees", t2.execute(count).fetchone()[0], "on call")
t1.execute("UPDATE doctors SET on_call = 0 WHERE name = 'ana'")
t1.execute("COMMIT")
print("T1 committed")
try:
    t2.execute("UPDATE doctors SET on_call = 0 WHERE name = 'ben'")
    t2.execute("COMMIT"); print("T2 committed")
except sqlite3.OperationalError as e:
    print("T2 failed:", e); t2.execute("ROLLBACK")
print("final:", t1.execute("SELECT name, on_call FROM doctors ORDER BY name").fetchall())
```

Output:

```text
T1 sees 2 on call
T2 sees 2 on call
T1 committed
T2 failed: database is locked
final: [('ana', 0), ('ben', 1)]
```

T2's snapshot predates T1's commit, so SQLite will not let T2 upgrade to a writer (internally a "busy snapshot" condition, reported as "database is locked"). T2 must roll back and retry; on retry it would count 1 and keep Ben on call. Two points to note: SQLite achieves this by allowing only one write transaction at a time (a form of serial execution for writers), and the application still has to catch the error and retry.

## Common mistakes / exam traps

- **Atomicity ≠ isolation.** Atomicity is about faults (all or nothing); isolation is about concurrency.
- **"C" is mostly the application's job.** The database enforces only declared constraints.
- **Read committed does not give a consistent view.** Read skew (non-repeatable reads) is still possible; backups and analytics need snapshot isolation.
- **Snapshot isolation is not serializable.** It permits write skew, even though it prevents dirty reads/writes, read skew and (with detection) lost updates. Oracle's "serializable" and PostgreSQL's "repeatable read" are SI.
- **Write skew vs lost update.** Lost update: both write the *same* object. Write skew: each writes a *different* object based on the same stale read. First-committer-wins catches the first, not the second.
- **`SELECT ... FOR UPDATE` cannot lock rows that do not exist yet.** Phantoms need predicate/index-range locks, materialized conflicts or serializable isolation.
- **Two-phase locking ≠ two-phase commit.** 2PL is a concurrency-control protocol on one database; 2PC is an atomic-commit protocol across nodes.
- **2PL's locks are held until commit**, not released after each statement; shared locks block writers.
- **SSI aborts; it does not block.** The application must be prepared to retry the whole transaction, not just the last statement.
- **Serializable ≠ strict serializable.** Serializability allows an order that contradicts real time.
- **"A participant can abort after voting yes."** No: a yes vote is a promise. After it, the participant must wait for the coordinator's decision (in doubt).
- **Blind retries can apply a transaction twice** when the commit succeeded but the reply was lost; use idempotency keys.

## Takeaway

Identify the actual allowed histories and atomicity scope; make retries an explicit part of the client contract.

Cheat sheet: which anomaly each level prevents (✓ = prevented).

| Anomaly | Read uncommitted | Read committed | Snapshot isolation | Serializable (serial / 2PL / SSI) |
|---|---|---|---|---|
| Dirty write | ✓ | ✓ | ✓ | ✓ |
| Dirty read | ✗ | ✓ | ✓ | ✓ |
| Read skew (non-repeatable read) | ✗ | ✗ | ✓ | ✓ |
| Lost update | ✗ | ✗ | depends (✓ if the DB detects it, e.g. PostgreSQL; ✗ in MySQL InnoDB RR) | ✓ |
| Write skew | ✗ | ✗ | ✗ | ✓ |
| Phantom causing write skew | ✗ | ✗ | ✗ | ✓ |

- MVCC visibility: ignore writes by transactions in progress at my start, aborted ones, and later ones; a version is visible if its creator is visible and its deleter is absent or invisible.
- Lost-update fixes: atomic `UPDATE x = x + 1`; `SELECT ... FOR UPDATE`; automatic detection (first committer wins); compare-and-set; siblings/CRDTs in replicated systems (LWW loses updates).
- Write-skew pattern: SELECT checks → decide → write changes the SELECT's result. Fixes: serializable, lock the rows checked, materialize conflicts.
- Serializability: serial execution (in-memory, stored procedures, one thread per partition); 2PL (S/X locks held to commit, predicate/index-range locks, deadlock detection, poor tail latency); SSI (optimistic MVCC, abort at commit on stale reads or writes that affect prior reads).
- 2PC: prepare → all yes? → coordinator logs decision (commit point) → commit, retried forever. Yes vote = promise. Coordinator crash after prepare → in-doubt participants hold locks. Fix: replicate the coordinator with consensus.

## Check yourself

Can two distinct-row writes violate an invariant under snapshot isolation? Answer: yes, when their decisions depend on the same snapshot predicate.

The practice problems below extend this check.

**Problem 1 (recall).** For each ACID letter, give a one-line definition and one thing it does *not* guarantee.

**Solution.** Atomicity: on a fault, all of a transaction's writes are discarded (abort), so it is all or nothing; it does not control what concurrent transactions see. Consistency: application invariants hold before and after each transaction; the database cannot check invariants it does not know about. Isolation: concurrent transactions do not interfere (ideally serializable); many databases default to weaker levels that still allow anomalies. Durability: committed data survives crashes (disk plus WAL, or replication); not absolute, since correlated failures, firmware bugs or corruption can still lose data.

**Problem 2 (classify).** Name the anomaly in each history and the weakest level that prevents it. (a) T1 writes x = 1 (uncommitted); T2 reads x = 1; T1 aborts. (b) T1 reads x = 10; T2 sets x = 20 and commits; T1 reads x = 20. (c) T1 and T2 both read stock = 1, both write stock = 0, and both create an order. (d) T1 and T2 both check "no booking for room 4 at 12:00", and each inserts a booking.

**Solution.** (a) Dirty read; read committed prevents it. (b) Non-repeatable read / read skew; snapshot isolation prevents it. (c) Lost update (both wrote the same object, and two items were sold from a stock of 1); snapshot isolation *with* lost-update detection, or atomic `UPDATE ... SET stock = stock − 1 WHERE stock > 0`, or serializable. (d) Write skew caused by a phantom (inserts of new rows); only serializable isolation (or materialized conflicts) prevents it, since there are no existing rows to lock.

**Problem 3 (MVCC visibility).** Transaction T20 starts while T18 and T19 are in progress. T15 committed before that, T17 aborted, and T21 starts after T20 and commits. Row `k` has versions: `a` (created 15, deleted 18), `b` (created 18, deleted 21), `c` (created 21). Row `m` has versions: `p` (created 15, deleted 17), `q` (created 17). T18 commits during T20's lifetime. What does T20 read for k and m?

**Solution.** Visible creators/deleters for T20: 15 ✓ (committed before start); 17 ✗ (aborted); 18 ✗ (in progress at start, even though it commits later); 21 ✗ (later txid). Row k: `a` has creator 15 visible and deleter 18 invisible → **visible**. `b`: creator 18 invisible → no. `c`: creator 21 invisible → no. So k = `a`. Row m: `p` has creator 15 visible and deleter 17 invisible (aborted) → **visible**; `q`: creator 17 aborted → no. So m = `p`. (Checked by evaluating the rules with the `sees()` function from Worked example 1's logic.)

**Problem 4 (lost update fixes).** An app does `n = SELECT views FROM pages WHERE id = 3; UPDATE pages SET views = n + 1 WHERE id = 3` at read committed. Give three fixes and say which you would choose.

**Solution.** (1) Atomic operation: `UPDATE pages SET views = views + 1 WHERE id = 3`; the database serializes the increments on the row's lock. (2) Explicit locking: `SELECT views ... FOR UPDATE` inside a transaction, so a concurrent incrementer waits. (3) Compare-and-set: `UPDATE pages SET views = n + 1 WHERE id = 3 AND views = n`, retrying on 0 rows (or run at an isolation level with automatic lost-update detection and retry on abort). Choose (1): simplest, no retries, no risk of forgetting a lock. For a hot counter in a replicated multi-leader setup, use a commutative counter (CRDT) rather than LWW.

**Problem 5 (2PL).** Under strict 2PL, T1 runs `read(A); write(B)` and T2 runs `read(B); write(A)`, interleaved as T1 read A, T2 read B, T1 write B, T2 write A. Show the lock table at each step and the outcome. Then explain how 2PL with an index-range lock prevents the on-call write skew.

**Solution.** Step 1: T1 holds S(A). Step 2: T2 holds S(B). Step 3: T1 requests X(B); incompatible with T2's S(B) → T1 waits for T2. Step 4: T2 requests X(A); incompatible with T1's S(A) → T2 waits for T1. Waits-for cycle T1 → T2 → T1 = deadlock; the detector aborts one (say T2), releasing S(B); T1 gets X(B), commits; T2 retries. On-call: both transactions' `SELECT ... WHERE on_call AND shift = 1` take a shared lock on the index range for shift 1. T1's update of Ana's row (in that range) needs an exclusive lock and waits for T2's shared lock; T2's update of Ben's row waits for T1's: deadlock, one aborts. On retry it sees only one doctor on call and does not go off. Exactly one doctor goes off call.

**Problem 6 (serial execution).** A payments system processes 20,000 transactions per second, each taking 80 µs of CPU in a single-threaded in-memory engine. Can one partition keep up? With the data split into 8 partitions and 10% of transactions touching two partitions, what concerns arise?

**Solution.** One thread can execute at most 1 s / 80 µs = 12,500 transactions per second, below 20,000, so one partition cannot keep up (utilization would be 20,000 × 80 µs = 1.6 > 1). With 8 partitions and evenly spread single-partition load, each would need 20,000/8 = 2,500 tx/s = 0.2 utilization, which is fine. But the 10% cross-partition transactions (2,000 per second) need coordination between the partitions involved, with all of them locked in step for the duration; these are much slower and stall both partitions' serial loops, so effective capacity falls well below the simple estimate, and skew (one hot partition) or a single slow transaction stalls everything behind it. Also, transactions must be submitted as stored procedures, with no interactive round trips.

**Problem 7 (SSI).** Explain the two situations in which SSI aborts a transaction, and why SSI waits until commit to abort in the first situation.

**Solution.** (1) Stale MVCC read: transaction T read a version while ignoring a newer write by a then-uncommitted transaction U; if U has committed by the time T commits, T's premise may be outdated, so T aborts. (2) Write affecting a prior read: T read some data, and later another transaction U writes to it; the database notices (through its record of recent readers, kept at index-range granularity) and notifies T, and when the second of the two tries to commit after the first committed a conflicting write, it aborts. SSI waits until commit in case (1) because aborting at read time could be unnecessary: T might be read-only (a read-only transaction on a snapshot cannot cause write skew), or U might still abort, in which case T's read was not stale after all.

**Problem 8 (2PC failures).** A coordinator with participants P1, P2 and P3 sends prepare. Describe what happens in each case: (a) P2 votes no; (b) all vote yes, the coordinator logs commit and crashes before sending anything; (c) all vote yes, P3 crashes after voting and before receiving commit.

**Solution.** (a) The coordinator decides abort (unanimity is required), logs it, and sends abort to all; P1 and P3, who voted yes, roll back. (b) All three participants are in doubt: they have promised to commit but have not heard the decision. They keep their locks and wait. When the coordinator restarts, it finds the commit record in its log and sends commit to all; they commit and release their locks. (Had it crashed *before* logging the decision, on recovery it would abort.) (c) The coordinator decided commit; P1 and P2 commit; the coordinator keeps retrying P3. When P3 recovers, its log shows the transaction as prepared (in doubt); it must not abort, and either asks the coordinator or receives the retried commit, then commits. The outcome is atomic: all three commit.

## Paired lab

Construct a distinct-row write skew under snapshot isolation. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/08-transactions.py)
- [Rust source](../examples/rust/08-transactions.rs)
