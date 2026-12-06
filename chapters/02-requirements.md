# 2. Defining Nonfunctional Requirements

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch02.html) by Martin Kleppmann and Chris Riccomini.

## Designing a social-feed workload
Define latency, freshness, and update cost independently. Compare the same input trace rather than comparing abstract system names.
### Users, posts, and edges

A follow table defines a directed graph. A feed is usually a top-k query over posts from followed authors; visibility and privacy filters are part of the query contract.
### Materializing the feed

Fan-out on read makes writes cheap but raises feed-query cost. Fan-out on write shifts cost to publishing, so one creator with a million followers makes a million updates. A hybrid pushes normal posts and pulls celebrity lists at read time.

## Performance measurements

Report offered load alongside achieved throughput and latency.
### Latency and response

Service time measures processing; response time includes queueing and network time. When workers saturate, response time can rise before throughput changes appreciably.
### Percentiles

The median is the middle response; a nearest-rank p99 at 1,000 samples is the 990th sorted value. One slow request in 100 may dominate some workflows; combining percentiles from separate hosts by averaging is not generally valid.
### Using latency metrics

Measure the user-facing boundary, record errors/timeouts, and segment by endpoint. A test driver that pauses submissions when a request is slow misses some queueing an independent arrival stream would see.

## Reliability and fault tolerance

A fault is a component problem; failure is loss of system service. Fault tolerance depends on whether the fault is within the design assumptions.
### Tolerance boundaries

Write down which failures to survive together; three replicas on one power feed are not three independent availability zones.
### Hardware and software

Hardware faults may be roughly independent; a bad binary can fail on every machine with the same trigger. Staggered deployment mitigates that correlation.
### Operators

Make dangerous operations reversible, scoped, and observable. Test restores so the first interaction with a restore procedure is not during an incident.

## Scalability

Evaluate how resource needs change as the workload grows, including key skew and data retention.
### Load variables

Feed traffic depends on followers per author and posting rate, not just account count. Estimate extreme but realistic keys.
### Sharing memory, disk, or nothing

A larger shared-memory host avoids network coordination; shared storage can simplify capacity sharing while centralizing a bottleneck; shared-nothing machines require explicit distribution and rebalancing.
### Choosing a scaling path

Measure before partitioning; prefer simple incremental options until a bottleneck forces coordination. Re-run load tests after changes because the bottleneck moves.

## Maintainability

Correctness after the next change matters as much as correctness today.
### Operability

Expose queue depth, oldest backlog age, replication lag, and recovery progress at the service boundary.
### Simplicity

Separate inherent complexity (conflicting operations) from accidental complexity (multiple duplicated schedulers).
### Evolvability

Version contracts and plan backfills with rollback checkpoints. A reversible release limits the cost of incorrect assumptions.

## Takeaway

State nonfunctional requirements with a workload, percentile, recovery boundary, and versioning plan.

## Check yourself

1,000 users each follow 20 authors; one author has 600 followers. Why is mean degree insufficient? Answer: a push system pays per post times that author's degree, and that key dominates bursts.

## Paired lab

Calculate a nearest-rank percentile with an explicit input trace. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/02-requirements.py)
- [Rust source](../examples/rust/02-requirements.rs)
