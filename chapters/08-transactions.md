# 8. Transactions

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch08.html) by Martin Kleppmann and Chris Riccomini.

## Scope and guarantees
A transaction groups operations under a contract; find the actual database behavior rather than inferring it from its use of the word ACID.
### ACID

Atomicity means grouped changes commit or abort together. Consistency here refers to invariants, isolation controls concurrent observation, and durability specifies persistence after commit within stated failures.
### Single item and multiple items

Atomic increment can prevent one lost update. Transferring between balances needs a contract covering both updates and any relevant reads.

## Weaker isolation

Isolation is about allowed histories, not whether two clients are allowed to run simultaneously.
### Read committed

Reads exclude uncommitted data; repeated reads may still change. A pair of queries can observe different committed points in time.
### Snapshot reads

MVCC supplies a common snapshot within the defined transaction scope. Snapshot isolation prevents some conflicts but can still permit distinct-row write skew.
### Lost updates

Reading 5 twice and writing 6 twice loses an increment. Use atomic arithmetic, a compare-and-swap, or locking and retries as appropriate.
### Predicate anomalies

Two workers read that both are on duty, then each marks a different worker off. Both writes may commit under snapshot isolation; locking existing rows alone may not prevent new matching rows (phantoms).

## Serializability

The committed outcome must match some serial transaction order. Strict serializability adds real-time order of nonoverlapping transactions.
### Serial execution

One execution lane makes ordering clear and reduces coordination overhead for short preplanned work. Slow calls or cross-partition transactions can make it unsuitable.
### Two-phase locking

Hold locks according to a growing/shrinking discipline. To cover predicates, lock ranges or use an equivalent mechanism; detect deadlocks.
### Serializable snapshots

Track relevant read/write dependencies and abort cases that could produce a nonserializable history. Clients must retry the whole transaction.

## Cross-node atomicity

All participants need a durable decision plus rules for recovering uncertainty.
### Two-phase commit

Participants durably prepare before voting yes; afterward they must learn commit or abort. A prepared participant can block on coordinator outage without an independently available decision.
### Different systems

Distributed transactions require compatible prepare/commit protocols. Where unavailable, use an outbox or explicit compensations and document externally observable intermediate states.
### Within one database

An engine can combine replicated decisions with multiple shards. This improves decision availability but does not eliminate cross-shard round trips.
### Message effects

Committing state and an input position together prevents double application within that scope. External effects still need an idempotency or reconciliation boundary.

## Takeaway

Identify the actual allowed histories and atomicity scope; make retries an explicit part of the client contract.

## Check yourself

Can two distinct-row writes violate an invariant under snapshot isolation? Answer: yes, when their decisions depend on the same snapshot predicate.

## Paired lab

Construct a distinct-row write skew under snapshot isolation. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/08-transactions.py)
- [Rust source](../examples/rust/08-transactions.rs)
