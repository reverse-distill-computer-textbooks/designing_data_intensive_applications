# 11. Batch Processing

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch11.html) by Martin Kleppmann and Chris Riccomini.

## Local pipelines
Batch jobs operate on finite inputs. Keep original inputs immutable until downstream output is verified.
### Log query

Parse records, filter successful requests, and aggregate by route. Treat malformed input explicitly and report skipped records; silently ignoring them biases results.
### Small tools or custom code

Pipes compose operators and apply backpressure. A single program can track typed errors and share parsing logic when shell quoting and intermediate formats become fragile.
### Sorting or hashing

A hash table counts unique keys in memory, using O(cardinality) space. An external sort streams sorted runs with bounded memory and groups equal adjacent keys.

## Distributed jobs

Parallel workers need durable input, task assignment, and a commitment rule for outputs.
### Distributed filesystems

Large blocks spread bytes across machines and may enable data-local scheduling. Keep metadata and block-recovery assumptions explicit.
### Object stores

Disaggregated storage decouples compute lifespan from data retention. Use immutable object names plus explicit manifests instead of assuming directory rename is atomic.
### Orchestration

Represent job dependencies as a DAG. Retry failed tasks from durable inputs and publish output only after all required partitions finish.

## Execution models

A map phase transforms independent records; a reduce phase combines groups.
### MapReduce

Map emits key-value pairs; shuffle groups by key; reduce produces results per group. Combiners are safe only when partial aggregation preserves the result.
### Dataflow engines

Fused stages avoid some intermediate writes; lineage can recover lost intermediate work but may increase replay cost.
### Network exchange

Repartitioning sends rows to remote workers; local combine can shrink bytes shuffled. One skewed partition can dominate completion time.
### Joining and grouping

Broadcast a genuinely small dimension table; shuffle both large tables by join key when necessary. A hot join key may need skew-specific handling.
### Declarative queries

SQL gives an optimizer freedom to reorder operators where semantics permit. Verify actual plans rather than treating written query order as execution order.
### DataFrames

A DataFrame pipeline can be lazy and optimized as a plan, or eager in memory; know which boundary materializes data.

## Where batch fits

Use batch when bounded recomputation is simpler and meets freshness requirements.
### ETL

Extract stable inputs, transform with reproducible code, and load into a versioned target. Quarantine invalid rows with auditable reasons.
### Analytics

A partitioned daily metric can be reprocessed cheaply if late events are assigned to the correct date and results overwrite rather than double-append.
### Learning pipelines

Version training datasets and feature logic; compare feature generation against serving to detect training/serving skew.
### Serving derived output

Publish a validated snapshot by switching an authoritative pointer. Readers see old or new data rather than partially built tables.

## Takeaway

Use immutable inputs and safely published outputs, and account for shuffle, skew, and bounded memory.

## Check yourself

Can mean of worker means give a global mean? Answer: only when group sizes match; merge sum/count pairs instead.

## Paired lab

Merge sum/count pairs without averaging group averages. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/11-batch.py)
- [Rust source](../examples/rust/11-batch.rs)
