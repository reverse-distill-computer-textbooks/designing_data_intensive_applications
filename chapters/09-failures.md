# 9. The Trouble with Distributed Systems

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch09.html) by Martin Kleppmann and Chris Riccomini.

## Partial failure
One node can fail while other nodes make progress; a slow node can be indistinguishable from a failed node for a finite observation.

## Unreliable communication

Treat status responses as evidence rather than global knowledge.
### What TCP cannot promise

TCP orders bytes on one connection, not operations across reconnections. An application that disconnects before receiving a response does not know whether the peer committed.
### Practical network faults

Congestion, asymmetric reachability, and broken routes can affect some peers without failing all traffic. Test failover with independent per-direction impairment.
### Failure detection

Missed heartbeats raise suspicion; they do not prove death. New leadership still needs an authority mechanism.
### Timeouts and queueing

An aggressive deadline triggers retries under overload; retries increase offered load. Apply bounded retries, jitter, and admission control.
### Timing assumptions

Synchronous models give known bounds; asynchronous models do not. Many practical protocols preserve safety indefinitely while relying on eventual stable timing for progress.

## Unreliable clocks

Separate elapsed time, physical timestamps, and logical order.
### Monotonic and wall clocks

Use process-local monotonic clocks for durations. Wall clocks are useful for timestamps but can jump or drift; comparing monotonic timestamps across hosts is generally meaningless.
### Clock synchronization

Time synchronization has an uncertainty bound under given assumptions; network asymmetry limits accuracy.
### Depending on clocks

Use intervals and uncertainty where clock guarantees are essential. Sorting writes by physical time can misorder causal updates or lose data.
### Pauses

A paused process can resume after its lease has expired. A once-valid local check does not guarantee future access.

## What counts as truth

Require objective protocol evidence for decisions with external consequences.
### Majority evidence

Two majorities intersect under the same membership. Intersection is useful only if overlapping voters obey rules about terms and durable votes.
### Leases and fencing

Pass a monotonically increasing token to the protected resource and have it reject old tokens. The check must occur on the resource, not solely in the requester.
### Arbitrary faults

A Byzantine model allows arbitrary or inconsistent behavior, unlike crash-stop. Extra redundancy, authentication, and protocol assumptions depend on which model is chosen.
### Model assumptions

List network, clock, process, and disk assumptions beside each guarantee. Never carry a proof into a different failure model by analogy.
### Testing and formal analysis

Model small histories, inject delays and crashes, and compare outputs to a reference checker. A passing randomized run is evidence, not exhaustive proof.

## Takeaway

Timeouts create uncertainty. Fencing, explicit assumptions, and testable invariants make that uncertainty manageable.

## Check yourself

Why won't checking a lease immediately before execution ensure exclusivity? Answer: the process can pause between the check and its effect.

## Paired lab

Reject a stale lease holder with a resource-side fencing token. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/09-failures.py)
- [Rust source](../examples/rust/09-failures.rs)
