# 1. Trade-Offs in Data Systems Architecture

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch01.html) by Martin Kleppmann and Chris Riccomini.

## Operational and analytical workloads
Transactional systems serve small, latency-sensitive reads and writes. Analytics typically reads many historical rows to produce relatively few aggregates. An index on order ID helps a checkout lookup but not a scan for quarterly revenue by category. OLTP and OLAP describe workload shapes, not permitted SQL syntax.
### Transactions versus analytics

Compare rows touched per request, mutation rate, and freshness target. At 1,000 orders/s, a metric query scanning a month should not compete for the same I/O budget as inserting a single order. A separate pipeline costs freshness and maintenance; keep a single engine while isolation targets are met.
### Warehouses

Copy transactional data into a warehouse to isolate scans and combine sources. Define an explicit lag target and reconcile source counts after backfills. A completed import is not proof that every source event was exported.
### Authoritative and derived state

Choose one source of truth for each fact. A search index, counter, or cache is a projection if it can be rebuilt from authoritative inputs and documented transformations. Deleting all copies of a user record must include secondary systems.

## Managed cloud or self-hosted

Compare costs under actual load and actual incident staffing, not the price of one virtual machine.
### Managed service trade-offs

A provider can absorb routine patching and backups; your team still owns schemas, recovery testing, and failure handling. Egress and proprietary APIs can make migration costly.
### Cloud-native architecture

Disaggregated storage can let compute scale independently. Its extra hops can add tail latency and require caching; avoid assuming an object store implements a POSIX filesystem.
### Operating cloud deployments

Monitor request error budgets and provider dependencies. Run a restore drill with credentials that survive a regional outage; a backup without a tested recovery path is not a recovery plan.

## Distributed or one node

First establish a single-node baseline; multiple machines are justified by measurable capacity, resilience, or geography requirements.
### Distribution hazards

An RPC timeout does not tell you whether the operation ran. Use an explicit idempotency contract for retries, not merely a longer deadline.
### Microservices and functions

Bounded responsibilities can align with team ownership. Separate deployments introduce network and schema contracts; avoid splitting a multi-record invariant across services without an explicit coordination design.
### Cloud versus tightly coupled computing

Cloud clusters favor separate failure domains and shared networks; HPC workloads may depend on fast interconnects and precisely scheduled collectives. An embarrassingly parallel scan and synchronous simulation require different designs.

## Legal and social constraints

Specify retention and jurisdiction boundaries before creating copies. Use secondary copies, backups, and audit exports as part of the data inventory; do not assume deleting the serving row erases the rest.

## Takeaway

Separate serving, analytical, and authority concerns before deciding where to run the system.

## Check yourself

Why split the checkout database from a monthly sales dashboard? Answer: to isolate scan resource consumption; price in ingestion lag, replay, and reconciliation.

## Paired lab

Compare push and pull work for a derived feed. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/01-architecture.py)
- [Rust source](../examples/rust/01-architecture.rs)
