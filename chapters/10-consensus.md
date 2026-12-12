# 10. Consistency and Consensus

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch10.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After working through this chapter you should be able to:

- Define linearizability precisely, judge a small client history as linearizable or not (by hand and with a brute-force checker), and distinguish it from serializability.
- Explain where linearizability is needed (locks, leader election, uniqueness constraints, cross-channel timing), which replication methods can provide it, and state the CAP theorem correctly together with its limits.
- Compute Lamport timestamps, hybrid logical clock values and vector clocks for a trace, and say what each can and cannot tell you about causality.
- Explain total order broadcast, why it is equivalent to consensus and to a linearizable compare-and-set register, and use it to enforce a uniqueness constraint.
- State the consensus properties (uniform agreement, integrity, validity, termination) and the FLP result, and walk through Raft-style leader election, log replication and the commit rule with terms and quorums.
- Describe what coordination services such as ZooKeeper and etcd provide (locks and leases with fencing, membership, service discovery) and their limits.

## Linearizable operations
Each operation appears to take effect at an instant between start and finish, consistent with the object specification and real-time constraints.

Chapter 6 showed that replicas can disagree temporarily, giving weak guarantees such as eventual consistency. **Linearizability** (also called atomic consistency, strong consistency, immediate consistency or external consistency) is the strongest single-object guarantee: the system behaves **as if there were only one copy of the data, and all operations on it were atomic**. Clients cannot observe replication lag.

**Precise definition.** Consider a history of operations on an object (for example a register supporting `read()`, `write(v)` and `cas(old, new)`). Each operation has an invocation time and a response time as seen by the client. The history is **linearizable** if we can choose, for every operation, a single **linearization point** within its interval, such that:

1. If operation A completes before operation B starts (A's response precedes B's invocation), then A's point is before B's point (**real-time order** is respected).
2. Executing all operations one at a time in the order of their points gives exactly the results the clients observed, according to the object's sequential specification (a read returns the most recent write; a `cas` succeeds iff the current value equals `old`).

Operations that **overlap** in time may be placed in either order; that freedom is all the concurrency allowed. A key consequence is the **recency guarantee**: once any read has returned a new value, all reads that start afterwards (by any client) must return that value or a newer one. Values may not "flip back".

**Linearizability vs serializability.** These are easily confused, but different:

| | Serializability (chapter 8) | Linearizability |
|---|---|---|
| About | Isolation of **transactions**, which may touch many objects | **Recency** of reads and writes on a **single object** |
| Guarantee | Result equals *some* serial order of transactions | Result respects *real-time* order of operations |
| Real time? | No: the serial order may differ from commit time order | Yes |

A database providing both is **strictly serializable** (strong one-copy serializability). Two-phase locking and actual serial execution are typically linearizable; **serializable snapshot isolation is not**, because a read from a consistent snapshot deliberately does not see writes committed after the snapshot was taken. Plain snapshot isolation is not linearizable for the same reason.

### Recognizing violations

If a completed write sets x=7 and a later read returns old value 2 with no other write, the history cannot be linearized. Overlapping operations allow several candidate placements.

How to check a history by hand: draw each operation as a bar from invocation to response; for each read, ask "which write could it have seen?"; then try to place a point in every bar so that the sequence is legal. If no placement works, the history is not linearizable. For small histories a computer can simply try every order.

#### Worked example 1: a brute-force linearizability checker (run)

```python
from itertools import permutations

def linearizable(history, init=0):
    """history: list of (name, op, arg, result, start, end). Try every total
    order that respects real time and the register's sequential semantics."""
    n = len(history)
    for order in permutations(range(n)):
        pos = {i: k for k, i in enumerate(order)}
        # real-time constraint: if a ends before b starts, a must come first
        if any(history[a][5] < history[b][4] and pos[a] > pos[b]
               for a in range(n) for b in range(n)):
            continue
        val, ok = init, True
        for i in order:
            name, op, arg, res, s, e = history[i]
            if op == "write":
                val = arg
            elif op == "read":
                if res != val: ok = False; break
            elif op == "cas":
                old, new = arg
                success = (val == old)
                if success != res: ok = False; break
                if success: val = new
        if ok:
            return [history[i][0] for i in order]
    return None                     # no legal order exists

# register x starts at 0; times are arbitrary units
H1 = [("A:w1", "write", 1, None, 0, 10),
      ("B:r",  "read", None, 1, 2, 4),
      ("C:r",  "read", None, 0, 5, 7)]
H2 = [("A:w1", "write", 1, None, 0, 10),
      ("B:r",  "read", None, 0, 2, 4),
      ("C:r",  "read", None, 1, 5, 7)]
H3 = [("A:w1",       "write", 1, None, 0, 4),
      ("B:w2",       "write", 2, None, 1, 6),
      ("C:r",        "read", None, 2, 5, 8),
      ("D:cas(1,3)", "cas", (1, 3), False, 7, 9),
      ("A:r",        "read", None, 2, 10, 11)]
H4 = [("A:w1",       "write", 1, None, 0, 4),
      ("B:w2",       "write", 2, None, 1, 6),
      ("C:r",        "read", None, 2, 5, 8),
      ("D:cas(1,3)", "cas", (1, 3), True, 7, 9),
      ("A:r",        "read", None, 3, 10, 11)]
for name, h in [("H1", H1), ("H2", H2), ("H3", H3), ("H4", H4)]:
    print(name, linearizable(h))
```

Output:

```text
H1 None
H2 ['B:r', 'A:w1', 'C:r']
H3 ['A:w1', 'B:w2', 'C:r', 'D:cas(1,3)', 'A:r']
H4 None
```

Reasoning, step by step:

- **H1 (not linearizable).** Client A's write of 1 is in progress from 0 to 10. B reads 1 during [2, 4]; C reads 0 during [5, 7]. Both reads overlap the write, so each on its own is fine. But B finished (time 4) before C started (time 5), so B's point is before C's. B returned 1, so the write's point is before B's point, hence before C's point, so C must also see 1. C saw 0: the value flipped back. This is the classic recency violation, and exactly what a leaderless quorum system can produce (see Implementing reads and writes).
- **H2 (linearizable).** Swap the read results: B reads 0, C reads 1. Order B (sees initial 0), then the write, then C (sees 1). All points lie within their bars.
- **H3 (linearizable).** The writes of 1 and 2 overlap, so either can be last. C reads 2 and starts at 5, after w1 ended at 4, so w1 precedes C; therefore the order w1, w2, C works. D's `cas(1, 3)` fails because the value is 2, consistent with what D observed, and the final read returns 2.
- **H4 (not linearizable).** Now D's `cas(1, 3)` *succeeds*, so the value was 1 at D's point. w2 ended (6) before D started (7), and w1 ended (4) before D started, so both writes precede D; for the value to be 1 at D, w2 must come before w1. But C read 2 and started at 5, after w1 ended at 4, so w1 precedes C, which would make C read 1. Contradiction, so no order works.

The checker is exponential (n! orders), which is fine for teaching; real checkers (as used with Jepsen) prune the search but the problem is NP-complete in general.

### Using strong consistency

Use it for leader decisions and uniqueness if object semantics require global agreement. Do not assume individual linearizable keys make a cross-key transaction atomic.

Linearizability is costly, so when is it actually necessary?

**Locking and leader election.** A single-leader system must make sure there is exactly one leader (no split brain). One way: every node that starts up tries to acquire a lock, and the one that succeeds becomes leader. The lock must be linearizable: all nodes must agree who holds it. Coordination services such as ZooKeeper and etcd implement such locks using consensus (see Coordination services). Fencing (chapter 9) is still needed for the protected resource.

**Constraints and uniqueness guarantees.** A username or email must be unique; two people must not book the same seat; a bank balance must not go negative; stock must not be sold twice. Enforcing such a constraint *as data is written* needs a single up-to-date value that all nodes agree on, which is equivalent to acquiring a lock on the username, or a `cas` that sets the owner only if it is currently empty. Hard uniqueness constraints (like a unique index in a relational database) require linearizability; looser constraints (overbooking that can be fixed with an apology) can tolerate weaker models.

**Cross-channel timing dependencies.** Linearizability violations become visible when there is an *additional communication channel* the system does not know about. Example: a user uploads a video; the web server writes the file to object storage and then puts a "transcode video 1234" message on a queue. A transcoder picks up the message and reads the file. The message queue may be faster than replication inside the storage, so the transcoder may read an old version or get "not found", and silently produce a broken transcode. There are two channels (the storage and the queue) racing each other. With linearizable storage this race is impossible: once the write has completed, every later read sees it. Without it you must handle the race yourself (for example, include the file's version in the message and have the transcoder wait until it can read that version).

**Cross-key caveat (from the heading).** Linearizability is a property of each object separately. If keys x and y are each linearizable, a transaction that reads x and writes y is not atomic as a whole; multi-object guarantees need transactions (chapter 8) or must be built on top, for example by putting both operations through one consensus log.

### Implementing reads and writes

A leader alone is not enough if it may be stale. Use an appropriately established authority, such as a consensus-backed read barrier or a safe lease under explicit assumptions.

The simplest linearizable system has one copy, but that is not fault-tolerant. How do the replication methods of chapter 6 fare?

| Replication method | Linearizable? | Why |
|---|---|---|
| Single-leader | *Potentially* | If all reads and writes go to the leader (or to synchronously updated followers), it can be. But a node may *believe* it is leader when it is not (it was deposed during a pause or partition); a stale leader serving reads violates linearizability. With asynchronous replication, failover can lose committed writes, violating both durability and linearizability |
| Consensus algorithms (Raft, Paxos, Zab) | Yes | They resemble single-leader replication but include measures to prevent split brain and stale replicas; this is how ZooKeeper and etcd work |
| Multi-leader | No | Concurrent writes on several nodes are replicated asynchronously; conflicts arise, which is exactly what linearizability forbids |
| Leaderless (Dynamo-style) | Probably not | LWW conflict resolution based on time-of-day clocks is almost certainly nonlinearizable (clock skew, chapter 9); sloppy quorums break it; even strict quorums can be nonlinearizable (below) |

**Strict quorums are not enough.** Take n = 3 replicas, writes go to all three (w = 3) and reads to any two (r = 2), so w + r > n. A writer sets x = 1, and the write reaches replica 1 first while replicas 2 and 3 have not received it yet (the write is still in progress). Reader B queries replicas 1 and 2, sees {1, 0}, and returns the newer value 1. Then reader C, starting after B finished, queries replicas 2 and 3, sees {0, 0}, and returns 0. This is exactly history H1 above: not linearizable, even though the quorum condition holds. It *can* be made linearizable for plain reads and writes by having readers perform **synchronous read repair** (write the newest value they saw back to a quorum before returning) and writers read the latest state from a quorum before writing (this is the ABD algorithm). But a linearizable `cas` cannot be built this way: that needs consensus.

**Linearizable reads in a leader-based system.** A leader that wants to serve a read must be sure it is still the leader. Options:

- Put the read **through the log** like a write (simple, slow).
- A **read barrier / ReadIndex**: the leader records its current commit index, confirms by a round of heartbeats that a majority still accepts it as leader, waits until it has applied up to that index, then answers. etcd works this way. A follower can serve the read by asking the leader for the index and waiting until it has applied that far.
- A **leader lease**: the leader assumes nobody else can be elected for a period after a successful heartbeat round, and answers locally. This saves a round trip but is only safe under bounded clock drift and bounded pauses (chapter 9): an explicit timing assumption.

### Cost during disconnection

If both sides of a partition keep accepting unrestricted writes to one object, they can contradict real-time semantics. Preserving linearizability can require rejecting some requests.

Imagine two data centers with a network interruption between them. With multi-leader replication, each data center keeps working and replicates later: available but not linearizable. With single-leader replication, clients connected to the follower data center cannot reach the leader, so they cannot write and cannot make linearizable reads: linearizable but unavailable to them.

#### The CAP theorem, stated correctly

- If your application **requires linearizability** and some replicas are disconnected from the others by a network problem, those replicas cannot process requests while disconnected: they must either wait until the network is fixed or return an error. They are **unavailable**.
- If your application **does not require linearizability**, each replica can process requests independently even when disconnected (for example multi-leader): it stays **available**, but behaviour is not linearizable.

Formally (as proved by Gilbert and Lynch): it is impossible for a system to guarantee both **linearizability (C)** and **availability (A, every request received by a non-failed node gets a non-error response)** in a system that may experience **network partitions (P)**. Since partitions are a kind of fault you cannot opt out of, the useful reading is **"either Consistent or Available when Partitioned"**. When the network is working, a system can provide both.

**Limits of CAP** (why it is less useful than its fame suggests):

- "Pick 2 of 3" is misleading: P is not a choice, it is something that happens to you.
- It considers only **one consistency model** (linearizability) and **one kind of fault** (network partitions). It says nothing about node crashes, network delay, or weaker models such as causal consistency.
- Its notion of availability is very strict and differs from the everyday meaning (high uptime). A system that is "CP" in CAP terms can be highly available in practice, because a majority partition keeps working.
- It says nothing about **latency**, which is the cost you pay even when there is no partition. The PACELC formulation extends it: if Partitioned, choose Availability or Consistency; Else, choose Latency or Consistency.

#### Linearizability and network delays

Surprisingly few systems are linearizable in practice, and the main reason is **performance**, not fault tolerance. Even the RAM of a multi-core CPU is not linearizable: each core has its own cache and store buffer, so a write by one thread is not immediately visible to another unless a memory barrier is used. The CPU drops linearizability for speed, not because of partitions.

The same holds for distributed databases. It has been proved (Attiya and Welch) that if you want linearizability, the response time of reads and writes is at least proportional to the **uncertainty of delays** in the network. In a network with highly variable delays (most networks, chapter 9), linearizable reads and writes are inevitably slow. Weaker models can be much faster, which is why latency-sensitive systems often choose them.

## Generating identifiers and ordering

Unique, roughly chronological, causally meaningful, and globally sequential are different requirements.

Many systems need IDs for new records, events or transactions. Requirements differ, and stronger ones cost more:

| Requirement | Example technique | Cost |
|---|---|---|
| Unique | Random 128-bit UUID (v4); collisions are astronomically unlikely | No coordination |
| Unique and roughly time-ordered | Snowflake-style IDs (timestamp + node ID + per-node sequence), UUIDv7, ULID | No coordination, but order across nodes follows clocks, which may be skewed |
| Consistent with causality | Lamport timestamps, hybrid logical clocks | Piggyback on messages |
| Gap-free, globally sequential, linearizable | A single counter behind consensus | Coordination on every ID |

**Causality.** Event a **happened before** event b (written a → b) if a and b are on the same node and a came first, or a is the sending of a message and b its receipt, or there is a chain of such steps (transitivity). If neither a → b nor b → a, they are **concurrent** (a ∥ b). An ordering is **consistent with causality** if whenever a → b, a is ordered before b. Causal order is a *partial* order; linearizability implies a *total* order that is consistent with causality (since it respects real time). Causal consistency is the strongest consistency model that does not slow down because of network delays and remains available during partitions, which makes it attractive.

#### Worked example 2: Snowflake-style ID arithmetic (run)

A 64-bit ID: 1 unused sign bit, 41 bits of milliseconds since a chosen epoch, 10 bits of machine ID, 12 bits of per-machine sequence within a millisecond.

```python
ms_years = 2**41 / 1000 / 86400 / 365.25
print(f"41-bit ms range = {ms_years:.1f} years; machines = {2**10}; ids per ms per machine = {2**12}")
print("ids per second per machine =", 2**12 * 1000)
def make_id(ms, machine, seq): return (ms << 22) | (machine << 12) | seq
a = make_id(1_000, 7, 0); b = make_id(1_000, 3, 1); c = make_id(999, 900, 4095)
print("ids", a, b, c)
print("sorted:", [name for name, _ in sorted([("a", a), ("b", b), ("c", c)], key=lambda t: t[1])])
```

Output:

```text
41-bit ms range = 69.7 years; machines = 1024; ids per ms per machine = 4096
ids per second per machine = 4096000
ids 4194332672 4194316289 4193800191
sorted: ['c', 'b', 'a']
```

Check: a = 1000·2²² + 7·2¹² + 0 = 4 194 304 000 + 28 672 = 4 194 332 672 ✓. IDs sort by timestamp first, so c (ms 999) is first; within ms 1000, machine 3 sorts before machine 7 regardless of which was generated first. So the order is only as good as the clocks: if machine 900's clock is 5 ms fast, its IDs sort after IDs generated later elsewhere. Such IDs are unique and roughly ordered, but not consistent with causality.

### Logical clocks

On receive, a Lamport clock advances beyond local and received values. A happened-before edge implies increasing stamp, but the converse does not hold.

**Lamport timestamps.** Each node keeps a counter. Rules:

1. Before each local event (including sending), increment the counter: `c = c + 1`; a sent message carries `c`.
2. On receiving a message with counter `m`: `c = max(c, m) + 1`, and that is the receive event's timestamp.

A timestamp is the pair **(counter, node ID)**; compare counters first and break ties by node ID. This yields a **total order consistent with causality**. Proof sketch: along each step of a happened-before chain the counter strictly increases (rule 1 on the same node, rule 2 across a message), so a → b implies L(a) < L(b). The converse fails: L(a) < L(b) does not imply a → b; concurrent events get arbitrary relative order.

#### Worked example 3: Lamport timestamps and vector clocks on one trace (run)

Trace: P1 has a local event `a`, then sends m1 (event `b`) to P2. P3 has three local events `c`, `d`, `e`. P2 receives m1 (`f`), then sends m2 (`g`) to P3, which receives it (`h`). P1 then has a local event `i`. Vector clocks (one counter per process; on receive take the element-wise max, then increment your own entry) are computed alongside.

```python
procs = ["P1", "P2", "P3"]
L = {p: 0 for p in procs}
V = {p: {q: 0 for q in procs} for p in procs}
stamp, inflight = {}, {}
def local(p, e):
    L[p] += 1; V[p][p] += 1
    stamp[e] = ((L[p], p), dict(V[p]))
def send(p, e, msg):
    local(p, e); inflight[msg] = (L[p], dict(V[p]))
def recv(p, e, msg):
    lm, vm = inflight[msg]
    L[p] = max(L[p], lm) + 1
    for q in procs: V[p][q] = max(V[p][q], vm[q])
    V[p][p] += 1
    stamp[e] = ((L[p], p), dict(V[p]))

local("P1", "a"); send("P1", "b", "m1")
local("P3", "c"); local("P3", "d"); local("P3", "e")
recv("P2", "f", "m1"); send("P2", "g", "m2"); recv("P3", "h", "m2")
local("P1", "i")
for e in "abcdefghi":
    (l, p), v = stamp[e]
    print(e, p, "L =", l, "V =", [v[q] for q in procs])
print("total order:", sorted(stamp, key=lambda e: stamp[e][0]))
def vc_cmp(x, y):
    vx, vy = stamp[x][1], stamp[y][1]
    le = all(vx[q] <= vy[q] for q in procs); ge = all(vx[q] >= vy[q] for q in procs)
    return "->" if le and not ge else "<-" if ge and not le else "||"
for x, y in [("e", "f"), ("b", "h"), ("i", "h"), ("c", "g")]:
    print(x, y, "Lamport", stamp[x][0][0], stamp[y][0][0], "vector:", vc_cmp(x, y))
```

Output:

```text
a P1 L = 1 V = [1, 0, 0]
b P1 L = 2 V = [2, 0, 0]
c P3 L = 1 V = [0, 0, 1]
d P3 L = 2 V = [0, 0, 2]
e P3 L = 3 V = [0, 0, 3]
f P2 L = 3 V = [2, 1, 0]
g P2 L = 4 V = [2, 2, 0]
h P3 L = 5 V = [2, 2, 4]
i P1 L = 3 V = [3, 0, 0]
total order: ['a', 'c', 'b', 'd', 'i', 'f', 'e', 'g', 'h']
e f Lamport 3 3 vector: ||
b h Lamport 2 5 vector: ->
i h Lamport 3 5 vector: ||
c g Lamport 1 4 vector: ||
```

Hand check of the interesting steps: `f` receives m1 carrying 2 while P2's counter is 0, so `f` = max(0, 2) + 1 = 3. `h` receives m2 carrying 4 while P3's counter is 3, so `h` = max(3, 4) + 1 = 5. Ties at counter 3 (`i` on P1, `f` on P2, `e` on P3) are broken by node ID, giving i, f, e. Now compare: `b → h` (via m1 then m2) and indeed 2 < 5. But `i` (3) < `h` (5) and `c` (1) < `g` (4) although those pairs are concurrent; only the vector clocks reveal that: [3,0,0] vs [2,2,4] has entries going both ways, so `i ∥ h`.

**Why Lamport timestamps are not enough for uniqueness.** Suppose two users concurrently try to register the same username, and we say the request with the lower timestamp wins. That rule is correct *after the fact*, once you have seen all requests. But a node that has just received a request cannot decide immediately: it does not know whether another node is, right now, processing a request for the same name with a lower timestamp. It would have to ask every other node, and if one is unreachable the system halts. To decide *now*, you need to know when the order is **final**: that is total order broadcast.

**Vector clocks and version vectors.** A vector clock has one counter per process, so it can tell whether two events are ordered or concurrent: V(a) ≤ V(b) element-wise (and not equal) iff a → b. The cost is size proportional to the number of processes. **Version vectors** (chapter 6) are the closely related structure that databases attach to *values* (one counter per replica) to detect concurrent writes and keep both as siblings rather than silently dropping one as LWW does.

#### Worked example 4: hybrid logical clocks (run)

A **hybrid logical clock (HLC)** combines a physical timestamp with a logical counter: each timestamp is a pair (l, c), where l tracks the largest physical time seen so far and c is a counter used when l does not advance. HLCs are close to wall-clock time (useful for humans, TTLs and snapshot reads "as of" a time) yet, like Lamport clocks, never go backward and respect causality. Databases such as CockroachDB and YugabyteDB use them. Rules (pt = local physical clock reading):

```text
local or send:  l' = max(l, pt);  c = c + 1 if l' == l else 0;  l = l'
receive (lm, cm): l' = max(l, lm, pt)
                  c = max(c, cm) + 1  if l' == l == lm
                      c + 1           if l' == l only
                      cm + 1          if l' == lm only
                      0               otherwise
                  l = l'
```

```python
class HLC:
    def __init__(self): self.l, self.c = 0, 0
    def send(self, pt):
        old = self.l; self.l = max(old, pt)
        self.c = self.c + 1 if self.l == old else 0
        return (self.l, self.c)
    def recv(self, pt, m):
        lm, cm = m; old = self.l
        self.l = max(old, lm, pt)
        if self.l == old == lm: self.c = max(self.c, cm) + 1
        elif self.l == old: self.c += 1
        elif self.l == lm: self.c = cm + 1
        else: self.c = 0
        return (self.l, self.c)

A, B = HLC(), HLC()      # A's physical clock is 10 ahead of B's
m1 = A.send(110);        print("A send", m1)
print("B recv at pt 101", B.recv(101, m1))
print("B local at pt 102", B.send(102))
print("B local at pt 115", B.send(115))
m2 = A.send(111);        print("A send", m2)
print("B recv at pt 116", B.recv(116, m2))
```

Output:

```text
A send (110, 0)
B recv at pt 101 (110, 1)
B local at pt 102 (110, 2)
B local at pt 115 (115, 0)
A send (111, 0)
B recv at pt 116 (116, 0)
```

When B receives A's message stamped 110 while B's own clock says 101, a pure physical timestamp would put the receive *before* the send. HLC instead jumps l to 110 and bumps c, so the receive (110, 1) sorts after the send (110, 0). B's next local event at physical 102 still gets (110, 2). Once B's physical clock passes 110, l follows physical time again and c resets to 0. The gap between l and real time is bounded by the clock skew (10 here), unlike a pure Lamport counter which drifts arbitrarily far from wall time.

### Strong allocation

A single consistent counter gives unique increasing values; it can become a bottleneck. Reserve ranges if uniqueness matters more than allocation order across callers.

**Single counter.** One node (made fault-tolerant by consensus) hands out 1, 2, 3, ... Every ID needs a round trip to it, and it can become a throughput bottleneck. This gives gap-free, linearizable sequence numbers.

**Range (block) allocation.** Each node reserves a block of IDs from the central counter (say 1-1000 to node A, 1001-2000 to node B) and allocates locally from its block. Uniqueness is preserved and coordination happens once per block, but IDs are no longer ordered across nodes (B's ID 1001 may be issued before A's ID 7), and a crashed node leaves gaps.

#### Total order broadcast

Single-leader replication works because the leader puts all writes into one sequence. **Total order broadcast** (also called **atomic broadcast**, or a **shared log**) generalises this: a protocol for exchanging messages between nodes that guarantees two safety properties:

- **Reliable delivery:** no messages are lost; if a message is delivered to one node, it is delivered to all (non-faulty) nodes.
- **Totally ordered delivery:** messages are delivered to every node in the **same order**.

It must keep these properties despite node and network faults (messages are retried while the network is down). The order is fixed *at the time of delivery*: a node is not allowed to insert a message earlier in the order once later messages have been delivered. This is stronger than Lamport timestamps. Uses: **state machine replication** (each replica applies the same deterministic writes in the same order, as in database replication), serializable transactions that execute as stored procedures in log order, and fencing tokens (the log position is a monotonically increasing number; ZooKeeper's `zxid` is exactly this).

**Linearizable storage from total order broadcast.** To claim username `u`:

1. Append a message "claim u for me" to the log.
2. Read the log, waiting until your own message is delivered back.
3. If the first claim for `u` in the log is yours, you succeeded (commit); otherwise abort.

Because every node delivers the same messages in the same order, they all agree which claim came first. That gives linearizable *writes*. Reads still need care, because a node's copy of the log may lag: either append a read marker to the log and answer when it is delivered, or fetch the latest log position and wait until you have applied up to it (ZooKeeper's `sync()`, etcd's quorum reads), or read from a replica that is synchronously updated.

#### Worked example 5: uniqueness via a totally ordered log (run)

```python
log = []                                   # the totally ordered log (stand-in for consensus)
def broadcast(msg): log.append(msg)

class Replica:
    def __init__(self): self.owner, self.applied = {}, 0
    def catch_up(self):                    # apply delivered messages in log order
        for kind, user, node in log[self.applied:]:
            if kind == "claim" and user not in self.owner:
                self.owner[user] = node
        self.applied = len(log)
    def claim(self, user, node):
        broadcast(("claim", user, node))
        self.catch_up()                    # read the log up to and past our own entry
        return self.owner[user] == node

r1, r2, r3 = Replica(), Replica(), Replica()
print("node1 claims alice:", r1.claim("alice", "node1"))
print("node2 claims alice:", r2.claim("alice", "node2"))
print("node2 claims bob:  ", r2.claim("bob", "node2"))
for r in (r1, r2, r3): r.catch_up()
print("all replicas agree:", r1.owner == r2.owner == r3.owner, r3.owner)
```

Output:

```text
node1 claims alice: True
node2 claims alice: False
node2 claims bob:   True
all replicas agree: True {'alice': 'node1', 'bob': 'node2'}
```

Replica r3 never handled a request, yet after catching up it reaches the same conclusion: the decision is a deterministic function of the log. All the hard fault tolerance lives in making `broadcast` a real total order broadcast, which is consensus.

**Total order broadcast from a linearizable register (and why that is consensus too).** Conversely, given a linearizable increment-and-get register, attach to each message the next number from the register, send it to all nodes, and have each node deliver messages consecutively by number, waiting for any gap. Unlike Lamport timestamps, these numbers have **no gaps**, so a node that has message 6 and receives message 8 knows it must wait for 7. The catch is fault tolerance: if the node that took number 7 crashes before sending, everyone waits forever, unless the system can agree to skip 7 — which is consensus again. So building a fault-tolerant linearizable increment-and-get or compare-and-set register is as hard as consensus.

#### The equivalences

The following problems are equivalent: a fault-tolerant solution to any one can be turned into a solution to the others.

- **Consensus → total order broadcast:** run a sequence of consensus instances; instance k decides which message (or batch) is delivered in position k. Agreement makes every node deliver the same message at k; validity means it was really broadcast; integrity means it is delivered once.
- **Total order broadcast → consensus:** every node broadcasts its proposal; every node decides the **first** proposal it delivers. Totally ordered delivery means all nodes see the same first message, so they agree.
- **Linearizable compare-and-set register → consensus:** a register starts empty; each node does `cas(empty, my_proposal)`; exactly one succeeds; everyone then reads the register and decides that value.
- **Consensus → linearizable CAS register:** route all operations on the register through a total order broadcast / consensus log and apply them in order, with reads made linearizable as above.

## Consensus

Agree on a decision while maintaining agreement and allowing progress under defined conditions.

**Single-value consensus.** One or more nodes **propose** values, and the algorithm **decides** on one of them. Formally a consensus algorithm must satisfy:

- **Uniform agreement:** no two nodes decide differently.
- **Integrity:** no node decides twice.
- **Validity:** if a node decides value v, then v was proposed by some node.
- **Termination:** every node that does not crash eventually decides some value.

The first three are **safety** properties; termination is a **liveness** property. Validity rules out trivial solutions (always decide `null`). Agreement and integrity are the core idea: everyone decides the same thing, and once decided you cannot change your mind. Termination formalises fault tolerance: the algorithm cannot simply wait forever for a crashed node (a "dictator" node that decides everything would satisfy the safety properties but not termination when it crashes). Consensus can tolerate up to f crashes only with n ≥ 2f + 1 nodes, i.e. a majority must be up and reachable (with Byzantine faults, n ≥ 3f + 1). Safety must hold even if a majority crashes or the network fails badly; termination may then be delayed.

**The FLP result.** Fischer, Lynch and Paterson proved (1985) that in the **asynchronous** system model, there is **no deterministic algorithm that always reaches consensus if even one node may crash**. Intuitively, a node can never distinguish a crashed process from a slow one, and the adversarial schedule can keep the system undecided forever. FLP does not make consensus impossible in practice; it says you need to step outside the pure asynchronous model: use **timeouts / failure detectors** (partial synchrony) or **randomisation**. Real algorithms (Paxos, Raft, Zab, Viewstamped Replication) are always safe, and terminate when the network is well behaved for long enough.

### Different expressions

Leader election, log replication, and agreed configuration changes share a need for coordinated decisions. Atomic commit and consensus have different obligations.

Many problems turn out to be consensus in disguise:

| Problem | How it is consensus |
|---|---|
| Single-value consensus | The definition above |
| Linearizable compare-and-set | Decide which of the concurrent `cas` operations succeeds |
| Total order broadcast / shared log | Decide the message in each log position |
| Leader election / locks / leases | Decide which node holds the role in this term; all must agree, or split brain follows |
| Uniqueness constraints | Decide which of the concurrent claims wins |
| Membership / configuration changes | Decide the new set of nodes (and all nodes must switch at a consistent point in the log) |
| Atomic commitment | Decide commit or abort for a distributed transaction |

**Atomic commitment vs consensus.** In atomic commit (two-phase commit, chapter 8), the outcome is constrained by the votes: it must be **abort if any participant votes no**, and may be commit only if **all** vote yes. In consensus, *any* proposed value is an acceptable decision. Also, 2PC is not fault-tolerant consensus: if the coordinator crashes after participants have voted yes, they are stuck **in doubt** until it recovers (it blocks, violating termination). Atomic commit *can* be built on consensus: collect the votes, then use a consensus-replicated coordinator (or a consensus instance) to record the commit/abort decision, so the decision survives the crash of any single node.

### Production patterns

Raft-like protocols use terms, majority election, and log matching. The application should expose only committed state and correctly handle replay.

Most practical consensus systems (Raft in etcd and many databases, Zab in ZooKeeper, Multi-Paxos, Viewstamped Replication) implement **total order broadcast directly** with a leader rather than running independent single-value instances.

#### Epochs and quorums

Each of these protocols numbers its leaders with a monotonically increasing **epoch** (Raft: *term*; Paxos: *ballot number*; Zab: *epoch*; Viewstamped Replication: *view number*). Within an epoch the leader is unique. Two rounds of voting make this safe:

1. **Election round:** a node that suspects the leader is dead starts a new epoch with a higher number and asks for votes. It becomes leader only with votes from a **quorum** (majority). A node votes at most once per epoch (and stores its vote durably).
2. **Proposal round:** to decide anything (append a log entry), the leader sends the proposal to all nodes and waits for a **quorum** to accept it. A node accepts only if it is not aware of a leader with a higher epoch.

Because the election quorum and the proposal quorum overlap in at least one node, a proposal accepted in epoch e is known to at least one voter of any later election, and the rules ensure that a new leader learns about it. And because a deposed leader (stale epoch) needs a quorum to accept its proposals, it will find out it is deposed before it can decide anything. This is the same idea as fencing tokens (chapter 9): the epoch number is the token.

#### Raft walked through

State per node: `currentTerm`, `votedFor` (both durable), the log (each entry has a term and a command), `commitIndex`. Roles: follower, candidate, leader.

**Leader election.**

1. Followers expect periodic heartbeats (empty `AppendEntries`) from the leader. If none arrives within a **randomised election timeout** (e.g. 150-300 ms; randomisation makes simultaneous candidacies and split votes unlikely), the follower becomes a candidate: increments `currentTerm`, votes for itself, and sends `RequestVote(term, candidateId, lastLogIndex, lastLogTerm)` to all.
2. A node grants its vote iff the candidate's term is not lower than its own (a higher term makes it adopt that term and become a follower), it has not voted for someone else in this term, and the candidate's log is **at least as up-to-date** as its own: the candidate's last entry has a higher term, or the same last term and a log at least as long.
3. A candidate with votes from a majority becomes leader and starts sending heartbeats. If it hears from a leader with a term ≥ its own, it steps down. If the timeout passes with no winner (split vote), it starts a new term.

**Log replication.**

1. Clients send commands to the leader, which appends them to its log and sends `AppendEntries(term, prevLogIndex, prevLogTerm, entries, leaderCommit)` to followers.
2. A follower rejects the request unless its log has an entry at `prevLogIndex` with term `prevLogTerm` (the **consistency check**). On rejection the leader decrements that follower's `nextIndex` and retries, until the logs agree; the follower then deletes any conflicting entries after that point and appends the leader's. This maintains the **Log Matching property**: if two logs have an entry with the same index and term, the logs are identical up to that index.
3. An entry is **committed** once the leader has stored it on a majority **and** it is from the leader's current term; all earlier entries are then committed too. (A leader never decides that an entry from an *older* term is committed just by counting replicas; such entries become committed indirectly when a current-term entry after them commits.) The leader advertises `commitIndex`, and every node applies committed entries in order to its state machine.

The election restriction and the commit rule together give **Leader Completeness**: any elected leader already has every committed entry, so committed entries are never lost.

#### Worked example 6: votes, commit index and log repair (run)

Five servers, logs shown as lists of entry terms (index 1 first). S1 was leader in term 3 and has crashed.

```text
S1 [1, 1, 2, 3, 3]   (down)
S2 [1, 1, 2, 3]
S3 [1, 1, 2, 3, 3]
S4 [1, 1, 2]
S5 [1, 1]
```

```python
def up_to_date(cand_log, voter_log):
    ct = cand_log[-1] if cand_log else 0
    vt = voter_log[-1] if voter_log else 0
    return ct > vt or (ct == vt and len(cand_log) >= len(voter_log))

def grant_vote(voter, cand_term, cand_id, cand_log):
    if cand_term < voter["term"]: return False
    if cand_term > voter["term"]:
        voter["term"], voter["voted_for"] = cand_term, None
    if voter["voted_for"] in (None, cand_id) and up_to_date(cand_log, voter["log"]):
        voter["voted_for"] = cand_id
        return True
    return False

logs = {"S1": [1, 1, 2, 3, 3], "S2": [1, 1, 2, 3], "S3": [1, 1, 2, 3, 3],
        "S4": [1, 1, 2], "S5": [1, 1]}
for cand in ("S4", "S2", "S3"):                  # each as sole candidate in term 4
    votes = 1                                    # votes for itself
    for v in ("S2", "S3", "S4", "S5"):
        if v != cand and grant_vote({"term": 3, "voted_for": None, "log": logs[v]}, 4, cand, logs[cand]):
            votes += 1
    print(cand, "would get", votes, "votes of 5 (needs 3)")

def commit_index(match, log, current_term, old_commit):
    n = len(match)
    for N in range(len(log), old_commit, -1):
        if sum(1 for m in match if m >= N) > n // 2 and log[N - 1] == current_term:
            return N
    return old_commit

leader = logs["S3"] + [4, 4]                     # S3 wins term 4 and appends two entries
print("leader log", leader)
for match in ([0, 7, 7, 3, 2], [0, 7, 7, 5, 2], [0, 7, 7, 6, 2], [0, 7, 7, 7, 2]):  # S1..S5
    print("match", match, "commit ->", commit_index(match, leader, 4, 4))

def append_entries(follower, prev_idx, prev_term, entries):
    if prev_idx > len(follower) or (prev_idx > 0 and follower[prev_idx - 1] != prev_term):
        return False, follower                   # consistency check failed
    return True, follower[:prev_idx] + entries   # drop conflicting suffix, append

def repair(leader, follower):
    next_idx, rounds = len(leader) + 1, 0
    while True:
        rounds += 1
        prev = next_idx - 1
        ok, res = append_entries(follower, prev, leader[prev - 1] if prev else 0, leader[prev:])
        if ok: return res, rounds
        next_idx -= 1

for name, f in [("S5", logs["S5"]), ("S2", logs["S2"]), ("stray", [1, 1, 2, 2, 2, 2])]:
    res, rounds = repair(leader, f)
    print(name, f, "->", res, "after", rounds, "AppendEntries calls")
```

Output:

```text
S4 would get 2 votes of 5 (needs 3)
S2 would get 3 votes of 5 (needs 3)
S3 would get 4 votes of 5 (needs 3)
leader log [1, 1, 2, 3, 3, 4, 4]
match [0, 7, 7, 3, 2] commit -> 4
match [0, 7, 7, 5, 2] commit -> 4
match [0, 7, 7, 6, 2] commit -> 6
match [0, 7, 7, 7, 2] commit -> 7
S5 [1, 1] -> [1, 1, 2, 3, 3, 4, 4] after 6 AppendEntries calls
S2 [1, 1, 2, 3] -> [1, 1, 2, 3, 3, 4, 4] after 4 AppendEntries calls
stray [1, 1, 2, 2, 2, 2] -> [1, 1, 2, 3, 3, 4, 4] after 5 AppendEntries calls
```

Interpretation:

- **Elections.** S4's last term is 2; S2 and S3 have last term 3, so they refuse; only S5 (last term 1) votes for S4: 2 votes, no majority. S2 (last term 3, length 4) is refused by S3 (same last term, longer log) but gets S4 and S5: 3 votes, so S2 *can* win. S3 can get everyone's vote. Note that if S2 wins, entry 5 (term 3, held only by S1 and S3) would be overwritten. That is safe: entry 5 was on only 2 of 5 servers, so it was never committed. Entry 4 (term 3), on S1, S2 and S3, was committed, and every possible winner (S2 or S3) has it: Leader Completeness in action.
- **Commit rule.** Suppose S3 wins term 4 with commitIndex 4 and appends entries 6 and 7 (term 4). With match indices [0, 7, 7, 5, 2], entry 5 is stored on S2, S3 and S4, a majority, but it is from term 3, so the leader does not commit it by counting. When S4 reaches 6, entry 6 (term 4) is on a majority, so commitIndex jumps to 6, committing entry 5 indirectly.
- **Log repair.** The leader starts with `nextIndex` = 8 for each follower and walks back one entry per rejection until the consistency check passes: for S5 the check passes only at prevLogIndex = 2, after 6 calls. The "stray" follower has extra term-2 entries from an old leader that never committed them; the check fails until prevLogIndex = 3 (term 2 matches), then entries 4-6 are replaced and entry 7 is appended. (Real implementations speed this up by having the follower report the conflicting term and its first index.)

#### Limitations of consensus

- **Cost of synchronous agreement.** Every decision needs a round trip to a majority (and durable writes), so consensus adds latency, especially across regions.
- **Majority required.** A minority partition is blocked (CAP in action); with n = 5, losing 3 nodes stops the system.
- **Throughput limited by one leader.** Large systems shard the data and run one consensus group per shard (as many Raft-based databases do), at the cost of cross-shard coordination.
- **Membership changes** are subtle (they need joint consensus or one-at-a-time changes so old and new majorities overlap).
- **Timeout sensitivity.** Failure detection uses timeouts, so in an environment with highly variable delays (e.g. geographically distributed nodes), nodes may wrongly suspect the leader, causing frequent elections in which no work gets done. Some protocols are also sensitive to unusual network faults (for example one flaky link causing leadership to bounce between nodes); additions such as a pre-vote phase mitigate this.

### Coordination services

Store small, sensitive coordination metadata rather than bulk records. Watches do not replace authoritative reads under all reconnection conditions.

**ZooKeeper** and **etcd** are often described as distributed key-value stores, but they are designed to hold small amounts of data that fit in memory (still written to disk for durability), replicated with a consensus algorithm (Zab and Raft respectively) across typically 3 or 5 nodes. Applications rarely use them directly; they are used through libraries or by other systems (historically HBase, Hadoop YARN, Kafka; Kubernetes stores all its cluster state in etcd). Their features:

- **Linearizable atomic operations.** Conditional writes (ZooKeeper: `setData` with an expected version; etcd: transactions `If(compare) Then(ops) Else(ops)`), giving a linearizable compare-and-set for locks and elections.
- **Total ordering of operations.** Every write gets a monotonically increasing ID (ZooKeeper `zxid`, etcd `revision`), usable as a **fencing token**.
- **Failure detection.** Clients keep a long-lived session with heartbeats. ZooKeeper **ephemeral nodes** are deleted automatically when the session times out; etcd attaches keys to a **lease** with a TTL that the client must keep alive. Either way, a crashed client's locks are released automatically.
- **Change notifications.** Clients can **watch** keys and be notified when they change (or a session's ephemeral node disappears), so they need not poll.

**Locks and leases (a recipe).** To acquire a lock in ZooKeeper: create an ephemeral, sequential node `/lock/req-` (the server appends a monotonically increasing number, e.g. `req-0000000017`). List the children; if yours has the lowest number, you hold the lock. Otherwise **watch the node immediately before yours** (not the lock root, which would wake every waiter at once, a "herd effect"), and re-check when it disappears. If the holder crashes, its session expires and its ephemeral node vanishes, waking the next waiter. etcd offers the same via leases and revisions. In both, pass the node's sequence number, `zxid` or the key's revision to the protected resource as a fencing token (chapter 9), because a holder can be paused past its session expiry.

**Leader election and work allocation.** The same mechanism elects a leader among several instances of a service (the lowest sequence number wins). Coordination services are also used to assign shards to nodes and to reassign them when nodes join or fail, by keeping the assignment in the store and having nodes watch it.

**Membership.** A coordination service can maintain the set of live nodes: each node registers an ephemeral key; the set of existing keys is the current membership, agreed by all because it is held in a consensus system. Failure detection still relies on timeouts, so a slow node may be declared dead, but everyone agrees on the decision, which is what matters.

**Service discovery.** Services register their network address (as ephemeral keys) on startup, and clients look them up or watch for changes. Service discovery does not strictly need consensus: DNS, with caching and stale reads, is the traditional solution and works well because availability matters more than linearizability for finding a service. Leader election *does* need consensus, so a client that wants to know the current leader of a shard benefits from the coordination service.

**Caveats.**

- **Read consistency.** In ZooKeeper, writes are linearizable but reads are served by whichever replica the client is connected to and may be stale (each session sees a consistent, sequential view); call `sync()` before a read to get an up-to-date answer. etcd reads are linearizable by default (quorum-confirmed), with an optional cheaper "serializable" (possibly stale) read.
- **Watches and reconnection.** A notification tells you *something changed*; it is not a substitute for reading the current state. ZooKeeper's classic watches fire once and must be re-registered, so changes between the notification and re-registration are only visible by reading. etcd watches resume from a given revision, but if that revision has been **compacted** away, the client must do a fresh read. After a reconnect or session expiry, re-read authoritative state before acting.
- **Not for bulk data.** All data is replicated to every node through one leader; large values or high write rates overload it. Store pointers and small metadata, not datasets.

## Common mistakes / exam traps

- **Confusing linearizability with serializability.** Linearizability: single object, real-time recency. Serializability: multi-object transactions, equivalent to *some* serial order. SSI is serializable but not linearizable.
- **"If w + r > n, reads are linearizable."** No: a read that overlaps an in-progress write can see the new value while a later read misses it (history H1). Linearizable reads need synchronous read repair, and CAS needs consensus.
- **"CAP: pick any two."** Partitions are not optional; the real choice is between linearizability and availability *during* a partition. CAP says nothing about latency, crashes or other consistency models.
- **Thinking linearizability is only about partitions.** Its main practical cost is latency proportional to delay uncertainty, even with no faults.
- **"Lamport timestamps detect concurrency."** They give a total order consistent with causality, but L(a) < L(b) does not imply a → b. Use vector clocks / version vectors to detect concurrency.
- **Lamport tiebreak.** Ties are broken by node ID, and the counter on receive is max(local, received) + 1, not received + 1.
- **"Lamport timestamps solve uniqueness."** You only know who wins after hearing from everyone; you need to know when the order is final (total order broadcast).
- **Raft vote rule.** "Up to date" compares the **last entry's term first**, then length. A longer log with an older last term loses.
- **Raft commit rule.** An entry from an earlier term is not committed just because it is on a majority; the leader commits only current-term entries by counting.
- **Consensus vs 2PC.** 2PC requires unanimity and blocks if the coordinator fails; consensus needs only a majority and decides any proposed value.
- **FLP misread as "consensus is impossible".** It applies to deterministic algorithms in the fully asynchronous model; timeouts or randomisation circumvent it, and safety never depends on timing.
- **Treating ZooKeeper reads as linearizable.** By default they may be stale; use `sync()`.
- **Forgetting fencing with coordination-service locks.** A lock holder can be paused past its session or lease expiry; the resource must check the zxid/revision.

## Summary / cheat sheet

```text
Linearizable: every op takes effect at one point inside [invoke, response]; points respect real time;
              sequential execution in point order reproduces all results. -> no value flips back.
Strict serializability = serializable + linearizable. SI/SSI are not linearizable.
Needed for: locks/leader election, uniqueness constraints, cross-channel timing.
Replication: single-leader potentially; consensus yes; multi-leader no; leaderless probably not
             (LWW, sloppy quorums, even strict quorums). Reads: through the log, ReadIndex, or lease (timing).
CAP: during a partition, choose linearizability OR availability (every non-failed node answers).
     Limits: one model, one fault, strict availability, no latency (PACELC adds E: latency vs consistency).
Linearizable latency >= proportional to network delay uncertainty (Attiya-Welch).

IDs: UUIDv4 unique | Snowflake 41b ms + 10b machine + 12b seq (69.7 years, 4096/ms/machine), clock-ordered |
     Lamport/HLC causal | single consensus counter gap-free | block allocation unique, unordered.
Happened-before: same node order, send->receive, transitive. Concurrent: neither.
Lamport: tick before each event; receive c = max(c, m) + 1; order by (c, node). a->b => L(a)<L(b), not converse.
Vector clock: element-wise max on receive, own entry +1; V(a) < V(b) <=> a -> b; else concurrent.
HLC (l, c): l = max seen physical time, c breaks ties; respects causality, stays within skew of real time.

Total order broadcast: reliable delivery + same order everywhere, fixed at delivery time.
Equivalent: consensus <-> TOB <-> linearizable CAS register (fault-tolerant versions).
Uniqueness via log: append claim, read until own claim delivered, first claim wins.

Consensus: uniform agreement, integrity, validity (safety) + termination (liveness). Needs majority: n >= 2f+1.
FLP: asynchronous + deterministic + 1 crash => no algorithm always terminates. Escape: timeouts, randomness.
Epochs (term/ballot/epoch/view) + 2 quorum rounds (elect, propose); quorums overlap -> no two decisions.
Raft: randomised timeout -> candidate (term+1, vote self) -> majority votes with log up-to-date check
      (last term, then length). AppendEntries consistency check (prevLogIndex/Term), truncate conflicts.
      Commit: on majority AND current term. Leader Completeness.
Limits: latency, majority needed, single-leader throughput, membership changes, timeout sensitivity.
ZooKeeper/etcd: small data, CAS/txn, zxid/revision (fencing), sessions/ephemeral nodes/leases, watches.
      Lock: ephemeral sequential node, lowest wins, watch predecessor. ZK reads may be stale (sync()).
```

## Takeaway

Real-time order, logical order, and agreement are separate; pick the weakest contract that preserves the invariant.

## Check yourself

Can a majority partition guarantee successful linearizable requests immediately after disconnection? Answer: it must first establish sufficient authority; the safety property does not imply an availability deadline.

(For example, if the old leader is in the minority, the majority must wait for an election timeout and elect a new leader in a higher term before serving linearizable requests.) More practice follows.

## Practice problems

**1. (Linearizability)** Register x starts at 0. A: `write(5)` during [0, 3]. B: `read() → 5` during [1, 2]. C: `write(6)` during [4, 9]. A: `read() → 6` during [5, 6]. B: `read() → 5` during [7, 8]. Is this history linearizable? What if A's second read returned 5 and B's second read returned 6?

**Solution.** First history: A's read [5, 6] returned 6, so C's write point is before A's read point (C's write is the only write of 6). A's read finished at 6, before B's read started at 7, so B's read comes after A's read and hence after the write of 6; nothing writes 5 after that (A's write of 5 ended at 3, before C's write started at 4). So B must read 6, but it read 5: **not linearizable** (the checker returns None). Second history: order w5, B reads 5, A reads 5 (point in [5, 6] before C's write point), C's write 6 (point in, say, [6, 7]), B reads 6. All points lie within their intervals and every read is legal: **linearizable** (the checker returns ['A:w5', 'B:r', 'A:r', 'C:w6', 'B:r']).

**2. (Lamport and vector clocks)** Processes X, Y, Z all start at 0. X sends m1 to Z (event x1). Y has a local event y1, then sends m2 to Z (y2). Z receives m2 (z1), then receives m1 (z2). X has a local event x2. Z sends m3 to X (z3), which X receives (x3). Give each event's Lamport timestamp and vector clock [X, Y, Z], then classify (x2, z2), (x1, z3), (y1, x2), (x2, x3).

**Solution.** x1: L=1, [1,0,0]. y1: L=1, [0,1,0]. y2: L=2, [0,2,0]. z1 = max(0, 2) + 1 = 3, [0,2,1]. z2 = max(3, 1) + 1 = 4, [1,2,2]. x2: L=2, [2,0,0]. z3: L=5, [1,2,3]. x3 = max(2, 5) + 1 = 6, [3,2,3]. Comparisons: x2 [2,0,0] vs z2 [1,2,2]: entries go both ways, **concurrent** (although L(x2) = 2 < 4). x1 [1,0,0] ≤ z3 [1,2,3]: **x1 → z3** (via m1). y1 [0,1,0] vs x2 [2,0,0]: **concurrent**. x2 [2,0,0] ≤ x3 [3,2,3]: **x2 → x3** (same process). (All values verified by script.)

**3. (CAP)** True or false, with a reason: (a) A system that stays linearizable during partitions cannot have high uptime. (b) CAP implies that a single-node database is "CA". (c) A leaderless store with w + r > n is CP. (d) Even without partitions, a linearizable system pays a latency cost.

**Solution.** (a) False: CAP availability means *every* non-failed node answers; a CP system can still keep the majority side running and achieve high uptime in practice. (b) Misleading/false: CAP is about systems that may experience partitions; a single node avoids partitions but is not fault-tolerant at all, so the label adds nothing. (c) False: strict quorums alone do not give linearizability (a read concurrent with a write can flip back), and with sloppy quorums or LWW, even less. (d) True: response time is at least proportional to network delay uncertainty (the Attiya-Welch result), which is why many systems choose weaker models.

**4. (Partitions and terms)** A 5-node Raft cluster {A, B, C, D, E} has leader A in term 8. The network splits into {A, B} and {C, D, E}. Describe what happens on each side, what A does with a client write, and what happens when the partition heals.

**Solution.** {A, B}: A still thinks it is leader of term 8 and accepts the write into its log, but can replicate it only to B: 2 of 5, not a majority, so the entry is never committed and A never acknowledges it to the client (the client times out). Linearizable reads at A must also fail: a ReadIndex round cannot get a majority of heartbeats (a lease-based read would be wrong once the lease runs out). {C, D, E}: they stop hearing heartbeats; after a randomised timeout, say C becomes a candidate in term 9, gets votes from D and E (their logs are no more up to date than C's, assuming equal logs), and becomes leader; this side serves reads and writes. On healing, A receives a message with term 9 > 8, steps down to follower, and C's AppendEntries consistency check makes A and B delete their uncommitted term-8 entries and adopt C's log. No committed data is lost, and the client's unacknowledged write is lost (it must be retried, ideally idempotently).

**5. (Raft voting)** A voter has currentTerm 6, has not voted in term 6, and its log's entry terms are [1, 2, 5, 5, 5]. Does it grant the vote to (a) a candidate in term 7 with log [1, 2, 5, 5]; (b) a candidate in term 7 with log [1, 2, 6]; (c) a candidate in term 6 with log [1, 2, 6, 6] if the voter (with log [1, 2, 5]) had already voted for X in term 6; (d) a candidate in term 5?

**Solution.** (a) Deny: last terms are equal (5), and the candidate's log is shorter (4 < 5). The voter still adopts term 7. (b) Grant: candidate's last term 6 > 5, so its log is more up to date even though shorter. (c) Deny: already voted for X in term 6, and votes are at most one per term. (d) Deny: the term is stale (5 < 6); the voter replies with term 6 and the candidate steps down. (Verified with the `grant_vote` function.)

**6. (Raft commit)** A leader in term 5 has log terms [1, 1, 2, 4, 4, 5, 5, 5] and commitIndex 3. The matchIndex values (leader included) for the 5 servers are given. Compute the new commitIndex for (a) [8, 8, 4, 4, 3]; (b) [8, 8, 6, 5, 3]; (c) [8, 6, 6, 4, 1].

**Solution.** Find the largest N > 3 with at least 3 servers having matchIndex ≥ N and log[N] = 5. (a) N = 5..8: only 2 servers ≥ 5. N = 4: four servers ≥ 4, but log[4] = 4 ≠ 5, so it cannot be committed by counting. Result: **3** (unchanged). (b) N = 6: servers with 8, 8, 6: 3 ≥ 6, log[6] = 5 ✓. Result: **6** (entries 4 and 5 committed indirectly). (c) N = 7, 8: only 1. N = 6: 8, 6, 6: 3 servers, log[6] = 5 ✓. Result: **6**.

**7. (Equivalences)** (a) Show how to solve single-value consensus given total order broadcast. (b) Show how to build a uniqueness check for usernames from a linearizable compare-and-set. (c) Why can a linearizable increment-and-get register not give fault-tolerant total order broadcast "for free"?

**Solution.** (a) Each node broadcasts its proposal; each node decides the value of the first message it delivers. All nodes deliver in the same order, so they decide the same value (agreement); it was proposed (validity); each node decides once, at its first delivery (integrity); termination follows from reliable delivery. (b) Keep one register per username, initially empty; a registration does `cas(empty, my_user_id)` on that register; it succeeds for exactly one client, and the others see failure. (c) Numbers from the register have no gaps, so receivers deliver in sequence and wait for missing numbers. If a node takes a number and crashes before sending its message, all nodes wait forever unless they agree to skip that number, and agreeing on that is itself consensus; a fault-tolerant linearizable register also needs consensus to implement.

**8. (HLC)** Nodes P and Q start at (0, 0). P has a local event at physical time 50, then sends a message at physical time 50. Q, whose clock is behind, receives it at physical time 47, then has local events at physical times 48 and 53. Give all HLC values.

**Solution.** P local at 50: l = max(0, 50) = 50 ≠ 0, so c = 0: **(50, 0)**. P send at 50: l = 50 unchanged, c = 1: **(50, 1)**. Q receive at 47 of (50, 1): l = max(0, 50, 47) = 50 = lm only, so c = cm + 1 = 2: **(50, 2)**. Q local at 48: l = max(50, 48) = 50 unchanged, c = 3: **(50, 3)**. Q local at 53: l = 53 changed, c = 0: **(53, 0)**. Causality is respected ((50, 1) < (50, 2)) even though Q's clock read 47 at the receive. (Verified by script.)

**9. (Coordination service)** In ZooKeeper, `/lock` has ephemeral sequential children `req-0000000031` (client A), `req-0000000034` (client B), `req-0000000032` (client C). Who holds the lock and what does each waiter watch? A then pauses for 40 s; its session timeout is 10 s. What happens, and how does the storage avoid corruption when A wakes up?

**Solution.** Sorted by sequence number: 31 (A), 32 (C), 34 (B). A holds the lock. C watches 31, B watches 32 (each watches its predecessor, avoiding the herd effect). During A's pause the session expires after about 10 s; ZooKeeper deletes A's ephemeral node 31; C's watch fires, C lists children, finds 32 is lowest and takes the lock. When A wakes, it still believes it holds the lock. If A and C pass their lock's zxid (or sequence number) as a fencing token to the storage, C's token is higher, so the storage rejects A's writes once it has seen C's. A will also learn of its session expiry when it next talks to ZooKeeper.

## Paired lab

Advance a Lamport clock on receive and check ordering versus causality. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/10-consensus.py)
- [Rust source](../examples/rust/10-consensus.rs)
