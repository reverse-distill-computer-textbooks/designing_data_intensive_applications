# 9. The Trouble with Distributed Systems

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch09.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After working through this chapter you should be able to:

- Explain partial failure and why it makes distributed systems fundamentally different from a single computer, and contrast the cloud approach with the supercomputer (checkpoint and restart) approach.
- Describe the ways a request over an asynchronous packet network can fail, explain why a timeout cannot tell you which one happened, and reason about choosing a timeout (2d + r, percentiles, retry amplification).
- Distinguish time-of-day clocks from monotonic clocks, do drift and NTP offset arithmetic, and show concretely how last-write-wins with clock skew silently loses a causally later write.
- Explain confidence intervals for clock readings and why a TrueTime-style commit wait of about 2ε gives a correct timestamp order.
- Show how a process pause (GC, VM suspension, swapping) breaks a lease, and how fencing tokens checked by the resource fix it.
- Define the standard system models (synchronous, partially synchronous, asynchronous; crash-stop, crash-recovery, Byzantine), safety vs liveness, and the quorum sizes for crash and Byzantine faults (2f + 1 and 3f + 1).

## Partial failure
One node can fail while other nodes make progress; a slow node can be indistinguishable from a failed node for a finite observation.

On a single computer, software is (ideally) deterministic: the same operation gives the same result, and a hardware fault usually makes the whole machine crash (kernel panic, blue screen) rather than return a wrong answer. Computers are deliberately designed so that a fault produces **total failure** rather than a subtly wrong result.

A distributed system has no such luxury. Some parts can be broken in unpredictable ways while others work fine. This is **partial failure**, and it is **nondeterministic**: if you send a message to another node, it may arrive, be lost, be delayed, or the node may have crashed, and you often cannot even find out which. That nondeterminism, not just the existence of faults, is what makes distributed systems hard.

The consequence for design: you must assume faults *will* happen and build fault tolerance into the software. You cannot test only the happy path; you have to deliberately inject faults (network drops, crashes, pauses, clock jumps) and check that the system still behaves acceptably. The goal is to build a **reliable system from unreliable components**, the same idea as error-correcting codes over a noisy channel or TCP over lossy IP. There is always a limit (an error-correcting code cannot fix a channel that is all noise), but the system can be far more reliable than its parts.

#### Cloud computing vs supercomputing

There is a spectrum of philosophies for large-scale computing:

| | High-performance computing (supercomputer) | Cloud / internet services |
|---|---|---|
| Typical work | Long batch jobs (weather simulation, physics) | Online services that must answer users at low latency |
| On a fault | Stop the whole job, fix the node, restart from the last **checkpoint** | Keep serving; route around the failed part |
| Partial failure | Escalated to total failure, like a single machine | Must be tolerated |
| Hardware | Specialised, reliable; nodes talk via shared memory or RDMA over special topologies | Commodity machines, higher failure rate, IP/Ethernet networks |
| Maintenance | Can take the system down | Rolling upgrades; "down for maintenance" is unacceptable |

Two consequences for internet-scale systems: in a cluster of thousands of nodes something is *always* broken, so a "stop everything on failure" strategy would mean never making progress; and nodes may be geographically distributed, talking over the slow and unreliable internet. Everything in this chapter assumes the cloud end of the spectrum.

## Unreliable communication

Treat status responses as evidence rather than global knowledge.

The systems in this book are **shared-nothing**: nodes have their own memory and disks and communicate only by sending messages over a network. Most such networks are **asynchronous packet networks** (Ethernet, IP): a node can send a packet, but the network gives no guarantee when, or whether, it arrives. When you send a request and expect a response, many things can go wrong:

1. The request is lost (unplugged cable, dropped by an overloaded switch).
2. The request is waiting in a queue and will be delivered later (network or recipient overloaded).
3. The remote node has crashed or been powered down.
4. The remote node is temporarily not responding (for example a long garbage-collection pause, see Pauses) and will respond later.
5. The remote node processed the request, but the **response** was lost.
6. The remote node processed the request, but the response is delayed (queued on the way back).

From the sender's point of view all six look identical: no response yet. The sender cannot tell whether the operation happened. The usual way to handle this is a **timeout**: after some time, give up waiting and assume the response will not come. But even after a timeout you still do not know whether the remote node received and processed the request; if the request is still queued, it may be delivered after the sender has given up. This is why retries need **idempotency** (see chapter 5 on idempotency keys and chapter 12 on exactly-once processing).

### What TCP cannot promise

TCP orders bytes on one connection, not operations across reconnections. An application that disconnects before receiving a response does not know whether the peer committed.

TCP gives you, on one connection: retransmission of lost packets, removal of duplicates, in-order delivery, checksums against corruption, and flow and congestion control. What it does **not** give you:

- **A bound on delay.** Retransmission hides loss by turning it into delay. A lost packet is noticed only after a retransmission timeout, so the application sees a stall.
- **End-to-end confirmation of processing.** A TCP ACK means the peer's kernel received the bytes. It does not mean the application read them, processed them, or durably committed anything. If the peer crashes after the ACK, the data can be lost.
- **Anything across connections.** If the connection breaks and you reconnect and resend, TCP has no idea the new bytes duplicate the old ones. Duplicate suppression across reconnects must be done by the application (request IDs, idempotency keys, deduplication tables). This is an instance of the **end-to-end argument** (chapter 13): the guarantee must be implemented at the endpoints that care.
- **Fault detection.** If the remote host is silent, TCP will eventually give up, but after minutes with default settings, and still without telling you what happened.

#### TCP vs UDP

UDP has no retransmission, no ordering and no flow control: a datagram either arrives or does not. Its advantage is that it never *waits*: there is no head-of-line blocking behind a lost packet and no retransmission stall. This makes it the right choice when **late data is worthless**: in a voice or video call, a sample that arrives 300 ms late is useless, so it is better to drop it (you hear a brief glitch) than to delay everything after it. The application then decides how to handle loss (in a phone call, the human says "could you repeat that?"). The trade-off is reliability against variability of delay. (Modern protocols such as QUIC run over UDP but rebuild reliability per stream; that is companion material.)

### Practical network faults

Congestion, asymmetric reachability, and broken routes can affect some peers without failing all traffic. Test failover with independent per-direction impairment.

Decades of networking have not made networks reliable. Operational experience and published studies of data centers repeatedly find that network faults are common, even in carefully run facilities, and that human misconfiguration of switches is a major cause. Redundant network gear helps less than you might hope because it does not protect against human error or bugs in the switch software. Public clouds add their own transient glitches, and wide-area links get cut by construction work or, famously, by sharks biting undersea cables.

Kinds of fault you should expect:

- **Network partition (netsplit):** one group of nodes cannot reach another, while each group works internally.
- **Asymmetric fault:** A can send to B, but B's packets to A are dropped. A thinks B is dead; B thinks everything is fine.
- **Partial reachability:** A reaches B, B reaches C, but A cannot reach C (non-transitive connectivity). Leader election that assumes "if I can reach the leader, everyone can" breaks here.
- **Gray failure / degraded links:** a NIC that silently drops most inbound packets but sends fine, or a link that falls back to a fraction of its normal throughput. These are often worse than a clean crash because they confuse failure detectors.
- **Extreme delays:** a software upgrade on a switch can trigger a topology reconfiguration during which packets are delayed for over a minute.

The practical rule: you do not have to *tolerate* every network fault (sometimes showing an error to the user is fine), but you must *know how your software reacts* to them and make sure it recovers. Deadlock, a cluster that stays unavailable after the network heals, or silent data deletion are not acceptable. That means deliberately triggering faults in testing (the idea behind chaos engineering and tools such as Jepsen), including one-directional loss.

### Failure detection

Missed heartbeats raise suspicion; they do not prove death. New leadership still needs an authority mechanism.

Many systems need to detect faulty nodes automatically: a load balancer stops sending requests to a dead backend; a single-leader database promotes a follower when the leader fails. Sometimes you get explicit feedback:

| Situation | What you may observe |
|---|---|
| Machine reachable but no process listening on the port | OS replies with a TCP RST (connection refused) |
| Process crashed but OS still running | A local script can notice and tell other nodes quickly, avoiding a timeout |
| You can query the data center's switches | Link-down detected at the hardware level via the management interface |
| A router knows the destination is unreachable | It may reply with ICMP Destination Unreachable |

None of these can be relied upon. A process can crash *mid-request* (you don't know how much work was done); the whole machine can be down, so nobody sends an RST; the router might itself be confused. Positive confirmation that a request *succeeded* requires a response from the application itself. In general you must assume you will get **no response at all**, and the only tool left is a timeout. Retrying a few times and then declaring the node dead is the norm.

Two important points:

1. **A failure detector produces suspicion, not truth.** Declaring a node dead is a guess. If it was merely slow, you now have two nodes both believing they are responsible (see Leases and fencing).
2. **Declaring a node dead has costs.** Its responsibilities move to other nodes, adding load. If the system was struggling because of high load, declaring an overloaded node dead pushes more load onto the others, making them slow and getting *them* declared dead: a **cascading failure**.

### Timeouts and queueing

An aggressive deadline triggers retries under overload; retries increase offered load. Apply bounded retries, jitter, and admission control.

**The timeout trade-off.** A long timeout means a long wait before a dead node is detected (users see errors or hangs meanwhile). A short timeout detects faults faster but risks declaring a node dead when it only had a temporary slowdown (a load spike, a GC pause), causing unnecessary failover, duplicated actions and extra load.

**If delays were bounded.** Suppose every packet is either delivered within d or lost, and a non-failed node always handles a request within r. Then every successful round trip finishes within 2d + r, and `timeout = 2d + r` would be a perfect failure detector: no response within that time *proves* a fault. Unfortunately, asynchronous networks have **unbounded delays**, and most servers cannot guarantee a maximum handling time. So no timeout is ever "correct".

#### Why delays vary: queueing

Variability of packet delay is mostly caused by **queueing**, the same phenomenon as a traffic jam:

- Several nodes send to the same destination at once; the **switch** queues packets for that output port. If the queue fills, packets are dropped and must be retransmitted.
- At the destination, if all CPU cores are busy, the **operating system** queues the incoming request until the application is ready.
- In virtualised environments, a running OS is often paused for tens of milliseconds while another virtual machine uses a CPU core; meanwhile incoming data is queued by the **virtual machine monitor**.
- **TCP flow control / congestion control** limits the sender's rate, so data queues at the *sender* before even entering the network.
- **TCP retransmission**: a lost packet is resent after a timeout, which the application sees as delay.

In public clouds and multi-tenant data centers, resources are shared, so a **noisy neighbour** using a lot of network or CPU can make your delays highly variable. Queueing delays grow sharply as utilisation approaches capacity.

#### Choosing a timeout

Because no bound exists, choose timeouts **experimentally**: measure the distribution of round-trip times over an extended period and across many machines, and pick a value that trades detection delay against the risk of false suspicion. Better still, adapt: continuously measure response times and their variability (jitter) and adjust timeouts automatically. The **Phi Accrual failure detector** (used in Akka and Cassandra) outputs a continuous suspicion level instead of a binary verdict; TCP's own retransmission timeout is computed adaptively in the same spirit.

**Retries amplify load.** If each of k layers in a call chain makes up to a attempts, one user request can become up to a^k calls at the bottom layer (3 attempts at each of 3 layers is 3^3 = 27). Timeouts that fire *because* the system is overloaded trigger retries that make the overload worse (a **retry storm**; the system can get stuck in this degraded state, a so-called metastable failure). Standard defences:

- Bounded retries with **exponential backoff and jitter** (randomised delays so clients do not retry in lockstep).
- Retry at only one layer, or use a **retry budget** (for example, retries may be at most 10% of requests).
- **Admission control / load shedding**: reject work early when queues are long, rather than accepting it and timing out later.
- Deadlines propagated with the request, so downstream services stop working on requests the caller has already abandoned.

#### Synchronous vs asynchronous networks

Why can't the data center network guarantee bounded delay, like the old telephone network? A classic digital phone call sets up a **circuit**: a fixed amount of bandwidth (a 64 kbit/s channel) is reserved along the entire route for the duration of the call. No queueing occurs, because each call's slot in each frame is already allocated, so the maximum end-to-end latency is fixed. This is a **synchronous network** with **bounded delay**.

Ethernet and IP are **packet-switched**: packets of all connections share link bandwidth opportunistically and wait in queues. They are optimised for **bursty traffic**. A phone call needs a constant, known number of bits per second; a file transfer or web request has no particular bandwidth requirement, it just wants to finish as soon as possible. With circuits you would have to guess a bandwidth: too low and the transfer is needlessly slow, too high and the circuit cannot be set up or capacity is wasted. Packet switching maximises utilisation of the wire at the price of variable delay.

So **unbounded delay is a design choice**, a cost/benefit trade-off: static partitioning of resources gives latency guarantees but lower utilisation; dynamic sharing gives better utilisation and lower cost but variable delays. (Quality-of-service prioritisation and admission control can emulate circuits to a degree, but such features are not generally available in multi-tenant data centers and public clouds.) Variable delay is not a law of nature.

### Timing assumptions

Synchronous models give known bounds; asynchronous models do not. Many practical protocols preserve safety indefinitely while relying on eventual stable timing for progress.

A **timing model** states what an algorithm may assume about delays. There are three standard ones (developed fully under Model assumptions):

- **Synchronous:** network delay, process pauses and clock error all have known upper bounds. Not realistic for most practical systems.
- **Partially synchronous:** the system behaves like a synchronous one *most of the time*, but sometimes exceeds the bounds for an unknown, finite period. This is the realistic model for most systems.
- **Asynchronous:** no timing assumptions at all; there may not even be a clock, so timeouts are impossible. Some algorithms work here, but it is very restrictive (see the FLP result in chapter 10).

The pattern in the heading paragraph is central to consensus algorithms: they are designed so that **safety** (nothing bad ever happens, e.g. two nodes never commit conflicting decisions) holds even when timing is arbitrarily bad, while **liveness** (progress) is only guaranteed during periods when timing is well behaved.

## Unreliable clocks

Separate elapsed time, physical timestamps, and logical order.

Applications use clocks for two different kinds of question:

- **Durations:** has this request timed out? What is the 99th percentile response time? How long until this cache entry or lease expires?
- **Points in time:** when was this article published? When does this certificate expire? What timestamp goes on this log line?

Each machine has its own clock, usually a **quartz crystal oscillator**. These are not perfectly accurate, so every machine has its own notion of time, slightly faster or slower than the others. Messages take a variable time to travel, so it is hard to compare times across machines. A third need, **ordering events** (which happened first?), is often confused with the other two; it is better served by logical clocks (chapter 10).

### Monotonic and wall clocks

Use process-local monotonic clocks for durations. Wall clocks are useful for timestamps but can jump or drift; comparing monotonic timestamps across hosts is generally meaningless.

**Time-of-day clock (wall-clock time).** Returns the current date and time according to a calendar, typically seconds or milliseconds since the Unix epoch (midnight UTC, 1 January 1970), *not counting leap seconds*. Examples: `clock_gettime(CLOCK_REALTIME)` on Linux, `System.currentTimeMillis()` in Java, `time.time()` in Python. Usually synchronised with NTP, so a timestamp from one machine *ideally* means the same as one from another. But:

- If the local clock is too far ahead, NTP may **step** it, so it appears to **jump backward** in time. It can also jump forward.
- **Leap seconds** have historically caused outages: a minute with 61 (or 59) seconds broke software that assumed time is smooth. Many large operators instead **smear** a leap second (adjust gradually over many hours), and leap seconds are scheduled to be abolished by 2035. Either way, wall-clock time is a calendar quantity, not a physical measurement.
- Resolution can be coarse on some systems.

These jumps make wall clocks **unsuitable for measuring elapsed time**.

**Monotonic clock.** Suitable for durations: `clock_gettime(CLOCK_MONOTONIC)`, `System.nanoTime()`, `time.monotonic()` / `time.perf_counter()`. It is guaranteed to **always move forward**. Its absolute value is meaningless (it might be nanoseconds since boot), so **comparing monotonic values from two different computers is meaningless**. NTP may adjust the *rate* at which it advances (**slewing**, by up to about 0.05%), but it never jumps. On a machine with several CPU sockets, the OS presents a consistent monotonic clock across them.

Rule: use a monotonic clock for timeouts, locally measured leases and latency measurement; use a time-of-day clock only when you need a point on the calendar, and never trust it for ordering across machines.

Illustration (simulated clocks, run under /tmp):

```python
# Simulated: NTP steps the wall clock back by 0.8 s while a request is running.
wall, mono = 1_700_000_000.000, 5_000.000   # wall: epoch seconds; mono: arbitrary origin
start_wall, start_mono = wall, mono
wall += 0.300; mono += 0.300                 # 300 ms of real work
wall -= 0.800                                # NTP step correction
wall += 0.200; mono += 0.200                 # 200 ms more work
print("wall-clock duration:", round(wall - start_wall, 3), "s")
print("monotonic duration: ", round(mono - start_mono, 3), "s")
```

Output:

```text
wall-clock duration: -0.3 s
monotonic duration:  0.5 s
```

A request that took 0.5 s appears to have taken minus 0.3 s by the wall clock: a timeout computed this way would not fire, and a latency metric would be nonsense.

### Clock synchronization

Time synchronization has an uncertainty bound under given assumptions; network asymmetry limits accuracy.

Monotonic clocks need no synchronisation; time-of-day clocks must be set from an external source, usually **NTP** servers, which in turn get time from more accurate sources such as GPS receivers or atomic clocks. Hardware clocks and NTP are fickle:

- **Drift.** Quartz runs faster or slower depending on temperature and manufacturing. A commonly assumed worst case for server clocks is **200 ppm** (parts per million). Drift arithmetic: error = drift rate × time since last sync.

  | Drift | Per 30 s | Per hour | Per day |
  |---|---|---|---|
  | 10 ppm | 0.3 ms | 36 ms | 0.864 s |
  | 50 ppm | 1.5 ms | 180 ms | 4.32 s |
  | 200 ppm | 6 ms | 720 ms | 17.28 s |

  A clock resynchronised every 30 s can be off by 6 ms from drift alone at 200 ppm; one resynchronised once a day, by over 17 s.
- If a clock differs too much from the NTP server it may refuse to synchronise or be **forcibly reset**, so applications see time jump.
- A node accidentally **firewalled off** from NTP can drift for a long time unnoticed.
- NTP accuracy is limited by **network delay**: it cannot do better than the uncertainty in the round trip. Over congested networks, errors of 100 ms or more have been observed.
- Some NTP servers are wrong or misconfigured; clients query several and discard outliers.
- **Virtual machines**: the hardware clock is virtualised; when a VM is paused, the application later sees the clock suddenly jump forward.
- On devices you do not control (phones, laptops), users may set the clock to an arbitrary time.

High accuracy is possible with effort: financial regulations require some trading systems to keep clocks within 100 microseconds of UTC, achievable with GPS receivers, the **Precision Time Protocol (PTP)** and careful monitoring.

#### Worked example 1: NTP offset and its error bound

A client sends a request at its local time t1; the server receives it at server time t2 and replies at server time t3; the client receives the reply at local time t4. NTP estimates:

```text
offset  θ = ((t2 − t1) + (t3 − t4)) / 2      (server clock minus client clock)
delay   δ = (t4 − t1) − (t3 − t2)            (round trip, excluding server processing)
```

Derivation: let the true offset be θ*, outbound delay a and return delay b. Then t2 = t1 + a + θ* and t4 = t3 − θ* + b. So (t2 − t1) + (t3 − t4) = a + θ* + θ* − b, giving θ = θ* + (a − b)/2. Also δ = a + b. Since a, b ≥ 0, the error (a − b)/2 lies in [−δ/2, +δ/2]. The estimate is exact only if outbound and return delays are equal.

Numbers (computed by script): the client is truly 40 ms behind the server (θ* = 40 ms); the request takes 10 ms, the server takes 2 ms, the reply takes 30 ms (a congested return path).

```text
t1 = 1000      t2 = 1000 + 10 + 40 = 1050      t3 = 1052      t4 = (1052 − 40) + 30 = 1042
θ = ((1050 − 1000) + (1052 − 1042)) / 2 = (50 + 10)/2 = 30 ms
δ = (1042 − 1000) − (1052 − 1050) = 42 − 2 = 40 ms
error = θ − θ* = 30 − 40 = −10 ms = (a − b)/2 = (10 − 30)/2       within ±δ/2 = ±20 ms ✓
```

The client would set its clock 10 ms wrong, and nothing in the four timestamps can reveal that: **asymmetry is invisible**. The only honest statement is "offset 30 ms ± 20 ms".

### Depending on clocks

Use intervals and uncertainty where clock guarantees are essential. Sorting writes by physical time can misorder causal updates or lose data.

Clocks are dangerous because their failures are **silent**. A defective CPU or broken network usually fails loudly; a clock that is slowly drifting just makes timestamps a bit wrong, and data is lost quietly. If you depend on synchronised clocks, you must **monitor the clock offsets** between all machines and declare a node dead (remove it from the cluster) if its clock drifts too far.

#### Timestamps for ordering events: last write wins (LWW)

Multi-leader and leaderless databases (chapter 6) often resolve conflicting writes with **last write wins**: keep the write with the greatest timestamp, discard others. If the timestamps come from the nodes' time-of-day clocks:

- A node with a lagging clock **cannot overwrite** values previously written by a node with a fast clock until the skew has elapsed. Writes are **silently dropped**, with no error to the application.
- LWW cannot distinguish writes that were *sequential in quick succession* from writes that were *truly concurrent*. Detecting concurrency needs version vectors (chapters 6 and 10).
- Two nodes can generate the same timestamp (low resolution); a tiebreaker (e.g. node ID) is needed, and it may contradict causality.

#### Worked example 2: LWW with 5 ms of skew loses a write

Node A's clock is exact; node B's clock is 5 ms behind. Times in ms.

```python
skew = {"A": 0, "B": -5}          # node clock = true time + skew
store = {}
def lww_put(node, true_t, key, val):
    ts = true_t + skew[node]
    cur = store.get(key)
    if cur is None or ts > cur[0]:
        store[key] = (ts, val, node)
        return f"accepted ts={ts}"
    return f"ignored ts={ts} (stored ts={cur[0]})"

print("w1", lww_put("A", 100, "x", 1))   # client 1 writes x=1 via A at true time 100
# client 2 reads x=1 at true time 101, then writes x=2 via B at true time 103
print("w2", lww_put("B", 103, "x", 2))
print("final", store["x"])
```

Output:

```text
w1 accepted ts=100
w2 ignored ts=98 (stored ts=100)
final (100, 1, 'A')
```

Step by step: w1 is stamped 100. Client 2 *saw* x = 1 and then wrote x = 2 three milliseconds later, so w2 is causally after w1. But B stamps it 103 − 5 = 98 < 100, so LWW keeps x = 1. The causally later write vanishes without any error, and both writes were acknowledged as successful. Even with excellent NTP (say ±1 ms) the same thing happens for writes closer together than the skew: "most recent" is only meaningful relative to clock accuracy. Logical clocks (chapter 10), based on counters rather than oscillators, are the safe alternative for ordering.

#### Clock readings have a confidence interval

A clock may report microseconds, but that does not mean it is accurate to microseconds. With NTP over a network, the error is easily several milliseconds, with spikes of 100 ms. It makes more sense to think of a clock reading as a **range**: "between 10.3 and 10.5 seconds past the minute, with 95% confidence". The bound can be estimated: for a GPS receiver or atomic clock the manufacturer states an error range; for NTP the uncertainty is roughly the drift since the last sync plus the server's own uncertainty plus the round-trip time to the server (as in worked example 1).

Most APIs return a single number and hide the uncertainty. A notable exception is Google's **TrueTime** API (used by Spanner), which returns an interval `[earliest, latest]`: the true current time is guaranteed (under its assumptions) to lie within it. Google keeps the interval small (on the order of 7 ms) by putting GPS receivers or atomic clocks in each data center.

#### Synchronised clocks for global snapshots: commit wait

Snapshot isolation (chapter 8) needs a monotonically increasing transaction ID so a transaction can tell which writes are "before" its snapshot. On one node a counter suffices; across data centers a global counter needs coordination. Can clock timestamps replace it? Only if we account for uncertainty. If two intervals do not overlap, A = [A_earliest, A_latest] and B = [B_earliest, B_latest] with A_latest < B_earliest, then B definitely happened after A. If they overlap, we cannot tell.

**Commit wait (Spanner-style):** when a transaction commits, it takes timestamp s = TT.now().latest and then **waits until TT.now().earliest > s** before making its writes visible. After the wait, the true time is certainly past s. Any transaction that starts afterwards, on any node, picks its own timestamp as `latest` of its interval, and `latest` is always ≥ the true time, which is already > s. So later transactions always get larger timestamps. The wait lasts about 2ε, where ε is the half-width of the interval.

Numbers (ε = 7 ms, true commit time 1000 ms): s = 1000 + 7 = 1007. Earliest = true − 7 exceeds 1007 once true time passes 1014: a wait of just over 14 ms = 2ε. (The simulation, stepping in whole milliseconds, reports 15 ms because it needs a strictly later millisecond.) A transaction T2 that starts at true time 1016 gets s2 = 1016 + 7 = 1023 > 1007 ✓. This is why Spanner invests in tight clocks: the smaller ε, the shorter every commit's wait.

### Pauses

A paused process can resume after its lease has expired. A once-valid local check does not guarantee future access.

Consider a single-leader database where the leader holds a **lease** from the other nodes: a lock with a timeout. To stay leader, it must renew the lease before it expires. A naive request-handling loop:

```python
while True:
    request = get_incoming_request()
    # make sure the lease has at least 10 seconds remaining
    if lease.expiry_time - time.time() < 10:
        lease = lease.renew()
    if lease.is_valid():
        process(request)       # e.g. write to shared storage
```

Two problems. First, it compares a lease expiry set by *another* machine with the *local* wall clock (use a monotonic clock and conservative margins instead). Second, and more fundamental: even with a perfect clock, the code assumes that very little time passes between `lease.is_valid()` and `process(request)`. If the thread is paused for 15 s right after the check, the lease has expired, another node has become leader, and this node goes on to process the request anyway, believing it is still leader.

Can a thread really pause that long? Yes:

- **Garbage collection.** Stop-the-world GC pauses in runtimes such as the JVM have lasted seconds, occasionally minutes. Concurrent collectors shorten but do not eliminate them.
- **Virtual machine suspension / live migration.** A VM can be suspended (memory saved to disk) and resumed later, or migrated to another host; the pause length is arbitrary.
- **Laptop or device sleep** when the lid is closed.
- **Context switches and CPU steal time.** The OS or hypervisor runs other threads or VMs; under heavy load the paused thread may wait a long time.
- **Synchronous disk I/O**, sometimes unexpected: lazily loading code, or writing to a network filesystem or network block device (e.g. cloud block storage), whose latency is network latency.
- **Swapping (paging).** A memory access causes a page fault; the thread waits for the page to be read from disk. Under memory pressure the system can **thrash**, spending most of its time paging.
- **SIGSTOP** (e.g. Ctrl-Z in a shell), sent accidentally by an operator, pauses the process until SIGCONT.

In all these cases the thread is **preempted** and has no idea; when it resumes it continues as if nothing happened. A node in a distributed system must assume that its execution can be paused for a significant length of time at *any* point, even in the middle of a function, while the rest of the world keeps moving and may declare it dead.

**Response-time guarantees.** Hard real-time systems (aircraft control, airbags) do guarantee deadlines, but this needs a real-time OS with guaranteed CPU scheduling, libraries documenting worst-case execution times, restricted dynamic memory allocation, and extensive testing. It is expensive and lowers throughput, so it is not used for typical data systems. **Limiting GC impact** is a practical middle ground: treat GC pauses like brief planned outages (stop routing requests to a node that is about to collect, let in-flight requests drain, collect, then resume), or use the runtime only for short-lived objects and restart processes periodically. These reduce pauses, but correctness must not depend on their absence.

## What counts as truth

Require objective protocol evidence for decisions with external consequences.

A node cannot know anything for sure: it can only make guesses based on the messages it has (or has not) received. A node that does not hear from another cannot tell whether that node failed or the network did. Worse, a node can be wrong about *itself*: with an asymmetric fault, a node receives messages but its replies are lost, so everyone else declares it dead while it believes it is fine; a node that wakes up from a GC pause thinks no time has passed. The way out is to rely on agreement under explicit rules rather than on any single node's opinion.

### Majority evidence

Two majorities intersect under the same membership. Intersection is useful only if overlapping voters obey rules about terms and durable votes.

Distributed algorithms rely on a **quorum**: decisions require votes from a minimum number of nodes, so no single node's judgement is decisive. If a quorum of nodes declares a node dead, it *is* considered dead, even if it is still running; it must accept that and step down.

The most common quorum is an **absolute majority**: more than half of the n nodes, i.e. ⌊n/2⌋ + 1. Why majorities: any two majorities of the same n nodes share at least one node, because |Q1| + |Q2| > n. So there cannot be two conflicting decisions each backed by a majority, provided the shared node never votes for both (it must store its votes durably, and votes must be scoped by a term/epoch number). With n = 2f + 1 nodes the system tolerates f crashed nodes, since the remaining f + 1 still form a majority:

| n | Majority | Crashes tolerated |
|---|---|---|
| 3 | 2 | 1 |
| 4 | 3 | 1 |
| 5 | 3 | 2 |
| 6 | 4 | 2 |
| 7 | 4 | 3 |

Four nodes tolerate no more crashes than three, and six no more than five, which is why odd cluster sizes are customary. "Same membership" matters: if the set of nodes changes, old and new majorities need not intersect, so membership changes must themselves go through the agreement protocol (chapter 10).

### Leases and fencing

Pass a monotonically increasing token to the protected resource and have it reject old tokens. The check must occur on the resource, not solely in the requester.

Often a system requires there to be **only one** of something: one leader per shard (to avoid split brain), one client holding a lock on a resource (to prevent corrupting concurrent writes), one user with a given username. If a node continues acting as "the chosen one" after the quorum has declared it dead, it can do damage. A classic bug pattern: a client acquires a lease on a file in shared storage, pauses (GC), its lease expires, a second client acquires the lease and writes, then the first client wakes up and also writes, believing its lease is still valid. The file is corrupted.

**Fencing tokens.** Every time the lock service grants a lock or lease, it also returns a **token**: a number that increases every time a lock is granted. Every write request to the storage must include the token. The storage remembers the highest token it has processed and **rejects any request with a lower token**.

#### Worked example 3: fencing token demo (run)

```python
class LockService:
    """Grants a lease of length ttl; every grant gets a larger token."""
    def __init__(self, ttl):
        self.ttl, self.holder, self.expires, self.token = ttl, None, -1, 0
    def acquire(self, client, now):
        if self.holder is None or now >= self.expires:
            self.token += 1
            self.holder, self.expires = client, now + self.ttl
            return self.token
        return None

class Storage:
    def __init__(self, fencing):
        self.fencing, self.max_token, self.log = fencing, 0, []
    def write(self, client, token, now):
        if self.fencing and token < self.max_token:
            return False                      # stale token: reject
        self.max_token = max(self.max_token, token)
        self.log.append((now, client, token))
        return True

def scenario(fencing):
    lock, st = LockService(ttl=10), Storage(fencing)
    t1 = lock.acquire("c1", 0)     # c1: token 1, lease until t=10
    # c1 checks its lease at t=1 (valid) ... then a 15 s GC pause
    t2 = lock.acquire("c2", 11)    # lease expired: c2 gets token 2
    ok2 = st.write("c2", t2, 12)
    ok1 = st.write("c1", t1, 16)   # c1 wakes up and writes with token 1
    return t1, t2, ok2, ok1, st.log

print("no fencing:", scenario(False))
print("fencing:   ", scenario(True))
```

Output:

```text
no fencing: (1, 2, True, True, [(12, 'c2', 2), (16, 'c1', 1)])
fencing:    (1, 2, True, False, [(12, 'c2', 2)])
```

Without fencing, the stale holder's write at t = 16 lands on top of c2's write: corruption. With fencing, storage has already seen token 2, so token 1 is rejected and c1 learns it lost the lock. Key points:

- The check is done by the **resource**, not by the client. A client that checks its own lease can always be paused right after the check; only the resource sees writes in the order they actually arrive.
- The lock service must issue **monotonically increasing** tokens. With ZooKeeper as lock service, the transaction ID `zxid` or the node version `cversion` can serve; etcd's revision number plays the same role (chapter 10).
- The resource must cooperate. If it cannot check tokens itself (say a plain file server), you can sometimes encode the token in the file name, or use a conditional write (compare-and-set) offered by the storage.
- Fencing protects against *inadvertent* misbehaviour (a paused or partitioned node), not against a node that deliberately sends a fake token: that would be a Byzantine fault.

### Arbitrary faults

A Byzantine model allows arbitrary or inconsistent behavior, unlike crash-stop. Extra redundancy, authentication, and protocol assumptions depend on which model is chosen.

So far we assumed nodes are unreliable but **honest**: they may be slow or never respond, but when they respond they tell the truth as they know it. A **Byzantine fault** is a node that behaves arbitrarily: it may send corrupted messages, claim to have received a message it never got, or send different values to different nodes. The **Byzantine Generals Problem** is the generalisation of reaching agreement when some participants may be traitors. A system is **Byzantine fault-tolerant (BFT)** if it keeps operating correctly when some nodes are malfunctioning or malicious.

**Quorum sizes.** Tolerating f crash faults needs n ≥ 2f + 1 nodes (majority quorums of f + 1). Tolerating f Byzantine faults needs **n ≥ 3f + 1**, i.e. more than two-thirds honest, with quorums of 2f + 1. Why: two quorums of size 2f + 1 among 3f + 1 nodes overlap in at least 2(2f + 1) − (3f + 1) = f + 1 nodes, so at least one node in the overlap is honest, and an honest node will not vouch for two conflicting values. And a quorum of 2f + 1 can still be assembled when f nodes refuse to answer, since 3f + 1 − f = 2f + 1.

| f | Crash: n, quorum | Byzantine: n, quorum, min overlap |
|---|---|---|
| 1 | 3, 2 | 4, 3, 2 |
| 2 | 5, 3 | 7, 5, 3 |
| 3 | 7, 4 | 10, 7, 4 |

**When BFT matters:** aerospace (radiation can flip bits in memory or CPU registers), and systems where several mutually untrusting organisations participate (blockchains and cryptocurrencies are designed for this). In a typical company's data center, all nodes are controlled by one organisation, so Byzantine protocols are usually not worth their cost. They also do not help against the most likely "malicious" case: an attacker who compromises one node through a software vulnerability can probably compromise all nodes running the same software, so BFT only helps if nodes run independent implementations. Authentication, access control, encryption and firewalls remain the main protection.

**Weak forms of lying** are still worth guarding against cheaply:

- Corrupted packets that slip past TCP/UDP checksums: add application-level checksums.
- Untrusted input from users: validate and sanitise (size limits, parsing, escaping).
- Wrong NTP servers: query several and reject outliers.

### Model assumptions

List network, clock, process, and disk assumptions beside each guarantee. Never carry a proof into a different failure model by analogy.

A **system model** is an abstraction that states what an algorithm may assume. It has a timing part and a node-failure part.

**Timing:**

| Model | Assumption | Realistic? |
|---|---|---|
| Synchronous | Bounded network delay, bounded process pauses, bounded clock error | No (for typical networks) |
| Partially synchronous | Behaves synchronously most of the time, but bounds may be exceeded for unbounded periods | Yes, the usual model |
| Asynchronous | No timing assumptions; no clocks or timeouts at all | Very restrictive |

**Node failures:**

| Model | Assumption |
|---|---|
| Crash-stop (fail-stop) | A node fails only by crashing; once crashed it never comes back |
| Crash-recovery | A node may crash at any time and may restart after an unknown time; stable storage survives the crash, in-memory state is lost |
| Byzantine (arbitrary) | A node may do absolutely anything, including deceiving others |

For real systems the most useful combination is **partially synchronous with crash-recovery**. The details matter: in crash-recovery, a node that voted in an election, crashed and came back must remember its vote, so the vote must be on stable storage (fsync before replying). And stable storage itself can fail (disk firmware bugs, a misconfigured disk mounted empty after reboot); a model cannot capture everything, so implementations still need code for "impossible" situations, even if that code just logs an error and exits for a human to fix.

#### Safety and liveness

To say an algorithm is **correct** we state its properties. For a fencing-token lock service:

- *Uniqueness:* no two requests for a fencing token return the same value.
- *Monotonic sequence:* if request x returned token tx and request y returned ty, and x completed before y began, then tx < ty.
- *Availability:* a node that requests a token and does not crash eventually receives a response.

These are two different kinds of property:

- **Safety:** *nothing bad happens*. If violated, you can point at the specific moment it was broken (the duplicate token was issued at 10:03:12), and the violation **cannot be undone**. Uniqueness and monotonicity are safety properties.
- **Liveness:** *something good eventually happens*. It usually contains "eventually". It may not hold at a given moment, but there is always hope it will be satisfied later (a response may still arrive). Availability and eventual consistency are liveness properties.

Distributed algorithms typically require **safety in all situations** allowed by the system model (even if all nodes crash or the whole network fails, the algorithm must never return a wrong result), while **liveness may come with caveats**: for example, progress only if a majority of nodes are up and the network eventually recovers. That matches the partially synchronous model: always safe, live during well-behaved periods.

#### Mapping models to the real world

Models are simplifications, and real hardware occasionally breaks their assumptions (stable storage that survives, nodes that remember what they stored). Hence the heading's rule: write the assumptions next to each guarantee (for example "linearizable if clocks drift < 200 ppm and the network is partially synchronous") and re-check any proof when the model changes.

### Testing and formal analysis

Model small histories, inject delays and crashes, and compare outputs to a reference checker. A passing randomized run is evidence, not exhaustive proof.

Because faults are rare and timing-dependent, ordinary tests almost never exercise the interesting interleavings. Approaches:

- **Formal methods.** Write a precise specification of the algorithm (for example in TLA+, or in a proof assistant) and either prove it correct or use a **model checker** that explores all reachable states up to some bound (number of nodes, messages, steps). Model checking has found real bugs in published protocols and production designs. Limits: it checks the *model*, not the code; bugs can creep in when translating to an implementation, and the state space must be bounded.
- **Fault injection / chaos engineering.** Run the real system and deliberately kill processes, partition the network, pause nodes, skew clocks. Tools such as **Jepsen** do this while recording a history of client operations, then check the history against a consistency model with a checker (like the linearizability checker in chapter 10). Netflix's Chaos Monkey popularised random fault injection in production.
- **Deterministic simulation testing (DST).** Run the whole distributed system inside a single-threaded simulator that controls *all* sources of nondeterminism: the network (delivery order, delay, loss), time (a simulated clock), disk faults and random choices, all derived from one **seed**. You can run huge numbers of randomised scenarios quickly (simulated time runs faster than real time), and when one fails, re-running with the same seed reproduces it exactly, turning a once-a-month heisenbug into a debuggable test case. FoundationDB is the well-known pioneer; TigerBeetle and others follow the approach. The cost: all I/O, time and randomness must go through interfaces the simulator can replace.

#### Worked example 4: a tiny deterministic simulation

This extends worked example 3 (same `LockService` and `Storage`): three clients repeatedly acquire a lease (ttl = 10), sometimes pause for 5 to 20 time units between acquiring and writing, then write. The invariant: "no write is accepted with a token older than one already in the storage log". Every random choice comes from `random.Random(seed)`.

```python
import random
# (LockService and Storage as in worked example 3)
def simulate(seed, fencing, clients=3, steps=200, ttl=10):
    rng = random.Random(seed)
    lock, st = LockService(ttl), Storage(fencing)
    state = {c: {"token": None, "resume": 0} for c in range(clients)}
    violations = 0
    for now in range(steps):
        for c in rng.sample(range(clients), clients):    # random scheduling order
            s = state[c]
            if now < s["resume"]:
                continue                                  # client is paused
            if s["token"] is None:
                s["token"] = lock.acquire(c, now)
            else:
                if rng.random() < 0.05:                   # pause before writing
                    s["resume"] = now + rng.randint(5, 20)
                    continue
                newest = max((t for _, _, t in st.log), default=0)
                if st.write(c, s["token"], now) and s["token"] < newest:
                    violations += 1                       # stale holder overwrote newer work
                s["token"] = None                         # release after one write
                if lock.holder == c and now < lock.expires:
                    lock.expires = now
    return violations

for f in (False, True):
    v = [simulate(seed, f) for seed in range(100)]
    print("fencing" if f else "no fencing",
          "- seeds with a violation:", sum(1 for x in v if x), "/100, total", sum(v))
print("same seed, same result:", simulate(42, False) == simulate(42, False))
```

Output:

```text
no fencing - seeds with a violation: 99 /100, total 333
fencing - seeds with a violation: 0 /100, total 0
same seed, same result: True
```

Without fencing, 99 of 100 random schedules hit the bug; with fencing, none do. Because the run is seeded, a failing seed can be replayed as often as needed while debugging. Note what this does and does not show: 100 passing seeds are evidence, not proof; a model checker would instead enumerate every schedule of a bounded model.

## Common mistakes / exam traps

- **"A timeout means the remote node is dead."** It means you did not get a response in time. The request may have been processed (only the response lost), or may be processed later. Retrying without idempotency can apply it twice.
- **"TCP gives exactly-once delivery."** Only within one connection and only to the peer's kernel. After a reconnect, duplicates are the application's problem; an ACK does not mean the application committed.
- **"Set the timeout to the maximum observed RTT."** There is no maximum in an asynchronous network; the next sample may exceed it. A timeout is a trade-off chosen from the distribution (ideally adaptive), and retries amplify load.
- **Using `time.time()` (wall clock) to measure durations or remaining lease time.** It can jump backward or forward. Use a monotonic clock, and never compare monotonic values across machines.
- **"NTP keeps clocks within a millisecond."** Accuracy is bounded by round-trip asymmetry and by drift between syncs; tens or hundreds of ms of error are possible, and the error is invisible in the NTP timestamps.
- **"LWW keeps the latest write."** It keeps the write with the largest *timestamp*. With skew, a causally later write can carry a smaller timestamp and be silently discarded.
- **Commit wait is about 2ε, not ε.** The wait runs from s = latest (true + ε) until earliest (true − ε) exceeds s.
- **"Checking the lease right before the write is safe."** A pause can happen between the check and the write. Only a resource-side fencing check closes the gap.
- **Fencing tokens checked by the client.** Useless: the client is the party that may be stale. The storage (or whatever performs the side effect) must check.
- **Byzantine quorum arithmetic.** Crash tolerance: n ≥ 2f + 1. Byzantine: n ≥ 3f + 1 with quorum 2f + 1. Four nodes tolerate one Byzantine fault, and also only one crash fault.
- **Confusing safety and liveness.** "Never two leaders in one term" is safety. "Eventually a leader is elected" is liveness. Availability is a liveness property.
- **"An even cluster size adds fault tolerance."** n = 4 tolerates 1 crash, same as n = 3, but needs a quorum of 3 instead of 2.

## Summary / cheat sheet

```text
Partial failure: some parts broken, others fine; nondeterministic. HPC escalates to total failure + checkpoint;
                 cloud must tolerate it.
No response means one of: request lost | queued | node crashed | node paused | response lost | response queued.
                 Only tool: timeout. Retries need idempotency.
Bounded delay d and handling time r: timeout 2d + r would be perfect; asynchronous networks are unbounded.
Delay sources: switch queues, OS queues, hypervisor, TCP flow/congestion control, retransmission, noisy neighbours.
Timeout choice: measure RTT distribution, adapt (Phi accrual). Retries: a attempts × k layers = a^k calls.
Circuit-switched (fixed bandwidth, bounded delay) vs packet-switched (bursty, high utilisation, unbounded delay).
TCP: ordered reliable bytes per connection; no delay bound, no end-to-end commit, nothing across reconnects.
UDP: no retransmission; use when late data is worthless (voice/video).

Clocks: time-of-day (epoch, NTP-stepped, can jump) vs monotonic (durations only, never jumps, local only).
Drift: error = ppm × 1e-6 × interval;  200 ppm -> 6 ms per 30 s, 17.28 s per day.
NTP: θ = ((t2−t1)+(t3−t4))/2, δ = (t4−t1)−(t3−t2); true offset within θ ± δ/2 (asymmetry invisible).
LWW + skew: a causally later write with a smaller timestamp is silently dropped.
TrueTime: [earliest, latest]; commit wait: s = latest, wait until earliest > s  (≈ 2ε).
Pauses: GC, VM suspend/migration, sleep, steal time, sync I/O, swapping, SIGSTOP: any line can pause.

Truth by quorum: majority = ⌊n/2⌋+1, tolerates ⌊(n−1)/2⌋ crashes; any two majorities intersect.
Fencing token: increases with every grant; the resource rejects token < max seen.
Byzantine: n ≥ 3f+1, quorum 2f+1, overlap ≥ f+1 (so ≥ 1 honest).
System models: synchronous / partially synchronous / asynchronous × crash-stop / crash-recovery / Byzantine.
Safety: nothing bad happens (violation at a point in time, irreversible). Liveness: something good eventually happens.
Testing: formal methods + model checking (TLA+), fault injection (Jepsen, chaos), deterministic simulation (seeded).
```

## Takeaway

Timeouts create uncertainty. Fencing, explicit assumptions, and testable invariants make that uncertainty manageable.

## Check yourself

Why won't checking a lease immediately before execution ensure exclusivity? Answer: the process can pause between the check and its effect.

The practice problems below extend this.

## Practice problems

**1. (Recall)** List the six things that may have happened when a client sends a request and receives no response, and say in which of them the operation was executed.

**Solution.** (1) Request lost; (2) request queued, to be delivered later; (3) remote node crashed; (4) remote node temporarily paused (e.g. GC) and will respond later; (5) request processed but response lost; (6) request processed but response delayed. The operation has definitely executed in (5) and (6); it *will* execute later in (2) and (4), possibly after the client has given up; it has not executed in (1); in (3) it depends on whether the crash came before, during or after processing. So the client cannot know, and must use idempotent retries or query the outcome.

**2. (Timeout arithmetic)** A data center guarantees (hypothetically) that packets are delivered within 4 ms or not at all, and your service always responds within 12 ms. (a) What timeout makes a perfect failure detector? (b) In reality, 20 RTT samples (ms) were 4, 5, 5, 6, 6, 6, 7, 7, 7, 8, 8, 9, 9, 10, 11, 12, 14, 18, 25, 41. Using the nearest-rank method (the p-th percentile is the value at position ⌈p/100 × n⌉ in sorted order), give p50, p90, p95 and the maximum, and explain why "timeout = 41 ms" is not a guarantee. (c) A request passes through 3 services, each of which makes up to 3 attempts. What is the worst-case number of calls reaching the bottom service?

**Solution.** (a) 2d + r = 2 × 4 + 12 = 20 ms. (b) n = 20. p50: position 10, value 8 ms. p90: position 18, value 18 ms. p95: position 19, value 25 ms. Maximum (position 20): 41 ms; the mean is 10.9 ms. The maximum of a sample is only the largest delay seen *so far*; delays are unbounded, so the next one can be larger (a GC pause, a switch reconfiguration). 41 ms would also make detection slow. A reasonable choice is a value somewhat above p95, updated adaptively, with several consecutive misses required before declaring a node dead: a deliberate trade-off, not a guarantee. (c) 3 attempts at each of 3 layers: 3^3 = 27 calls.

**3. (Drift)** A server's clock drifts at most 50 ppm and is synchronised every 15 minutes. What is the maximum drift-induced error just before a sync? If you need ±10 ms, how often must you sync (ignoring NTP's own error)?

**Solution.** 15 min = 900 s. Error = 50 × 10⁻⁶ × 900 = 0.045 s = 45 ms. For 10 ms: interval ≤ 0.010 / (50 × 10⁻⁶) = 200 s, so sync at least every 3 min 20 s. NTP's own uncertainty (round-trip asymmetry) adds to this, so in practice the interval must be shorter still.

**4. (NTP)** A client records t1 = 500, t4 = 560 (its clock); the server records t2 = 470, t3 = 475 (its clock). Compute θ and δ and give the interval in which the true offset lies. Which clock is ahead?

**Solution.** θ = ((470 − 500) + (475 − 560)) / 2 = (−30 − 85)/2 = −57.5 ms. δ = (560 − 500) − (475 − 470) = 60 − 5 = 55 ms. True offset in [−57.5 − 27.5, −57.5 + 27.5] = [−85, −30] ms. θ is server minus client and is negative, so the client's clock is ahead of the server's by between 30 and 85 ms. Check: the two ends are the extreme cases where the whole round trip happened on one leg: if the outbound delay were 0, the offset is t2 − t1 = −30; if the return delay were 0, it is t3 − t4 = −85.

**5. (LWW)** Nodes P and Q use LWW with wall-clock timestamps. Q's clock is 20 ms ahead of true time; P's is exact. At true time 1000 a user writes `cart = [book]` via Q. At true time 1010, having read the cart, the same user writes `cart = [book, pen]` via P. What ends up stored? How large must the gap between the two writes be for the second to win? Name a mechanism that would not lose it.

**Solution.** Write 1 timestamp = 1000 + 20 = 1020. Write 2 timestamp = 1010 + 0 = 1010 < 1020, so LWW keeps `[book]` and silently discards the pen. For write 2 to win it needs 1000 + gap > 1020: more than 20 ms of true time after write 1 (more than the skew). Fixes: logical timestamps that respect causality (Lamport clocks or hybrid logical clocks, where a write that read the earlier value gets a larger timestamp), version vectors that detect concurrency and keep siblings for merging, or a single leader that orders the writes.

**6. (Commit wait)** A TrueTime-like API has ε = 4 ms on node X. Transaction T1 commits on X at true time 2000. (a) What timestamp does it choose and until when must it wait? (b) Transaction T2 starts at true time 2009 on another node. Show that its timestamp exceeds T1's. (c) Suppose T1 skipped the wait and became visible immediately, and T2 starts at true time 2001 on node Y whose clock is tighter (ε = 1 ms). What goes wrong?

**Solution.** (a) s1 = latest = 2000 + 4 = 2004. Wait until earliest = true − 4 > 2004, i.e. until true time passes 2008: about 8 ms = 2ε. (b) Whatever node T2 runs on, its `latest` is ≥ the true time, so s2 ≥ 2009 > 2004 ✓ (with ε = 4, s2 = 2013). (c) T2 picks s2 = latest = 2001 + 1 = 2002 < 2004, even though T2 started after T1's writes became visible. T2's snapshot at timestamp 2002 would exclude T1 (timestamp 2004), so a client could see T1's effect, then start T2 and not see it: a violation of real-time order. Commit wait prevents this by making T1 visible only after true time exceeds 2004, after which every node's `latest` exceeds 2004 too.

**7. (Fencing)** A lock service issues tokens 41, 42, 43 to clients A, B, C in that order (each lease expired before the next grant). The storage receives writes in this arrival order: B(42), A(41), C(43), B(42). Which are accepted with resource-side fencing? What could happen if instead each client checked "my lease is still valid" before writing and the storage did no check?

**Solution.** The storage's max starts at 0. B(42): 42 ≥ 0, accept, max = 42. A(41): 41 < 42, reject. C(43): accept, max = 43. B(42): 42 < 43, reject. Accepted: B(42) and C(43). With client-side checks only, each client may have passed its check just before a pause, so all four writes could be accepted, ending with B's stale write on top of C's: corruption.

**8. (Models)** Classify each as safety or liveness: (a) every committed transaction is visible to all later reads; (b) a client that keeps retrying eventually gets a response; (c) at most one leader per term; (d) every proposed value is eventually decided or rejected. Then give the cluster size and quorum needed to tolerate 2 crash faults and 2 Byzantine faults.

**Solution.** (a) Safety: a violation is a specific read that missed a committed write, and it cannot be undone. (b) Liveness ("eventually"). (c) Safety. (d) Liveness. Two crash faults: n = 2f + 1 = 5, quorum 3. Two Byzantine faults: n = 3f + 1 = 7, quorum 2f + 1 = 5; two quorums of 5 out of 7 overlap in at least 3 nodes, of which at most 2 are faulty, so at least 1 is honest.

## Paired lab

Reject a stale lease holder with a resource-side fencing token. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/09-failures.py)
- [Rust source](../examples/rust/09-failures.rs)
