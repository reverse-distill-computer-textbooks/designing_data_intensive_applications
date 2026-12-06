# 13. A Philosophy of Streaming Systems

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch13.html) by Martin Kleppmann and Chris Riccomini.

## Integrating data systems
Use one authoritative data path plus explicit, rebuildable projections instead of unverifiable dual writes.
### Combining specialized tools

A warehouse, search engine, and online store can each answer different queries. Identify the source position and transformation version for each result.
### Combining bounded and continuous jobs

Replay a bounded prefix to build a result and then continue from its end in a live stream. Use the same transform semantics or compare parity before cutover.

## Unbundling storage

A database provides transactions, indexing, and replication together. Splitting them can improve workload fit but reintroduces contracts the bundled engine handled for you.
### Combining storage engines

Derive a search index from the durable order log. Record checkpoints and decide whether search results may lag order creation.
### Building around dataflow

Make changes flow from source through transformations with versioned contracts. Do not use every update trigger as a new independent authority.
### Watching computed state

Notify consumers when a derived view advances; expose freshness and result versions so clients can reason about inconsistencies.

## Aiming for correct systems

State which invariant lives at which boundary, and test failure histories.
### End-to-end guarantees

Transport delivery alone cannot prove the customer was charged once. Use an application request identity and transaction boundary where the effect occurs.
### Enforcing constraints

Uniqueness needs coordination over the value's authority; partitioning by that value can make enforcement local to one owning partition.
### Freshness and integrity

A view can be stale and internally correct for a known offset, or fresh and incorrect because a write was lost. Monitor both.
### Verification

Periodically recompute aggregates from authoritative data and compare hashes or counts at equivalent positions. Verify a gap before repairing; comparisons at different positions can legitimately differ.

## Takeaway

Derive redundant views from an authority and verify end-to-end effects at their true boundaries.

## Check yourself

Can two derived stores both be correct at different offsets? Answer: yes; report version and freshness so consumers know what comparisons mean.

## Paired lab

Materialize an idempotent latest-version projection from replay. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/13-dataflow.py)
- [Rust source](../examples/rust/13-dataflow.rs)
