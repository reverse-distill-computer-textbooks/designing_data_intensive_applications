# 10. Consistency and Consensus

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch10.html) by Martin Kleppmann and Chris Riccomini.

## Linearizable operations
Each operation appears to take effect at an instant between start and finish, consistent with the object specification and real-time constraints.
### Recognizing violations

If a completed write sets x=7 and a later read returns old value 2 with no other write, the history cannot be linearized. Overlapping operations allow several candidate placements.
### Using strong consistency

Use it for leader decisions and uniqueness if object semantics require global agreement. Do not assume individual linearizable keys make a cross-key transaction atomic.
### Implementing reads and writes

A leader alone is not enough if it may be stale. Use an appropriately established authority, such as a consensus-backed read barrier or a safe lease under explicit assumptions.
### Cost during disconnection

If both sides of a partition keep accepting unrestricted writes to one object, they can contradict real-time semantics. Preserving linearizability can require rejecting some requests.

## Generating identifiers and ordering

Unique, roughly chronological, causally meaningful, and globally sequential are different requirements.
### Logical clocks

On receive, a Lamport clock advances beyond local and received values. A happened-before edge implies increasing stamp, but the converse does not hold.
### Strong allocation

A single consistent counter gives unique increasing values; it can become a bottleneck. Reserve ranges if uniqueness matters more than allocation order across callers.

## Consensus

Agree on a decision while maintaining agreement and allowing progress under defined conditions.
### Different expressions

Leader election, log replication, and agreed configuration changes share a need for coordinated decisions. Atomic commit and consensus have different obligations.
### Production patterns

Raft-like protocols use terms, majority election, and log matching. The application should expose only committed state and correctly handle replay.
### Coordination services

Store small, sensitive coordination metadata rather than bulk records. Watches do not replace authoritative reads under all reconnection conditions.

## Takeaway

Real-time order, logical order, and agreement are separate; pick the weakest contract that preserves the invariant.

## Check yourself

Can a majority partition guarantee successful linearizable requests immediately after disconnection? Answer: it must first establish sufficient authority; the safety property does not imply an availability deadline.

## Paired lab

Advance a Lamport clock on receive and check ordering versus causality. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/10-consensus.py)
- [Rust source](../examples/rust/10-consensus.rs)
