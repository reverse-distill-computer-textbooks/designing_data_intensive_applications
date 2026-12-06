# 12. Stream Processing

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch12.html) by Martin Kleppmann and Chris Riccomini.

## Transmitting events
Events describe changes over time. Define order scope, durable identity, and retention before relying on replays.
### Messaging systems

Queue consumers can acknowledge tasks; crashes before acknowledgment cause redelivery under at-least-once delivery. Broker flow control matters during slow processing.
### Durable logs

Partitions retain records independently of individual consumers. Offsets refer to positions, not global event timestamps.

## Databases and change streams

Use one durable mutation path rather than writing separately to two systems and hoping both succeed.
### Keeping multiple stores aligned

Commit an authoritative record and outbox row together; relay the outbox asynchronously and reconcile periodically.
### Capturing committed changes

CDC reads committed history from a database. Establish an initial snapshot position and replay forward without skipping the handoff gap.
### Event history and current state

A table can be viewed as the latest state computed from changes; source events are not always reversible or retainable forever. Compaction and retention affect possible replays.

## Processing continuous input

Streaming is incremental state maintenance, not merely faster batch.
### Applications

Use streams for alerting and low-latency projections; batch may still be easier when inputs and outputs are bounded and minutes of lag are acceptable.
### Time and windows

Event time comes from the domain; processing time comes from execution. A watermark estimates progress, and late-event policy determines whether to discard, revise, or redirect delayed events.
### Joining streams

Bound the time between related events or specify state retention. A join can miss a valid match if the other side arrives after state expires.
### Recovering from failures

Checkpoint offsets and state coherently. Sequence-aware or idempotent sinks handle duplicates across retry boundaries.

## Takeaway

Define delivery, progress, event time, and late data policy separately from state recovery.

## Check yourself

Where does an event with timestamp 29 land in fixed windows of width 10? In [20,30), regardless of arrival order; your allowed-lateness policy decides whether it can still update it.

## Paired lab

Aggregate event-time windows under a monotonic watermark. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/12-streams.py)
- [Rust source](../examples/rust/12-streams.rs)
