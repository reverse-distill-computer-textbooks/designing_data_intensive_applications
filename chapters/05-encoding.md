# 5. Encoding and Evolution

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch05.html) by Martin Kleppmann and Chris Riccomini.

## Representations across boundaries
A wire format must survive version overlap, not only round-trip with itself.
### Native serialization

Language-native object serialization couples readers to runtime types and can be unsafe for untrusted input. Use a bounded data-only contract at cross-service boundaries.
### Text and binary representations

JSON is portable but implementations disagree about very large numbers unless a contract specifies precision. Binary JSON variants can save decoding work or improve size but are not automatically schema checked.
### Numbered fields

Protocol Buffers identify fields by stable numbers. Reserve deleted numbers, avoid incompatible type changes, and test old readers against new writers.
### Writer and reader schemas

Avro resolves a writer schema against a reader schema. Default values fill absent reader fields where compatible; readers still need writer schema access.
### Schema benefits

Schemas document intent and catch changes before deployment. Numeric ranges, units, and business meaning may require constraints beyond the IDL.

## Dataflow patterns

Choose the compatibility rule from who retains and consumes each version.
### Databases

New application instances read old rows; old instances may read new rows during rollout. Add optional fields first, backfill, then tighten invariants.
### APIs and RPC

Network calls differ from local calls: deadlines, retries, and uncertainty about prior effects are normal. Use bounded timeouts and explicit idempotency semantics.
### Durable workflows

Record progress between steps so retries resume from known points. External calls remain separate effects; a durable engine alone cannot make a non-idempotent charge safe to replay.
### Event-driven boundaries

A durable event can outlive several producer versions. Consumers must tolerate version overlap, duplicates, and replay across schema changes.

## Takeaway

Match compatibility to replay and rolling deployment; test version pairs and bound input parsing.

## Check yourself

Can a renamed field be safe in all formats? Answer: no. Semantics depend on names, numeric tags, compatibility configuration, and migration order.

## Paired lab

Decode a tagged record while skipping a future field. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/05-encoding.py)
- [Rust source](../examples/rust/05-encoding.rs)
