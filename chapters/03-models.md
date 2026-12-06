# 3. Data Models and Query Languages

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch03.html) by Martin Kleppmann and Chris Riccomini.

## Relations and documents
Model how data changes and how it is queried, not just the syntax of the API returning it.
### Objects and relations

Nested objects represent ownership naturally; in a relational model parent and child rows can carry independent constraints and be queried without loading the whole aggregate.
### Normal forms, duplication, joins

Maintain region names once if changed centrally. Copy a shipping address into a purchase when history must preserve the exact address at purchase time.
### Relationship cardinality

A many-to-many relationship fits a link relation with two foreign keys. Embedding both directions requires maintaining two representations and deciding which is authoritative.
### Analytical dimensions

A star schema stores events in a fact table plus flattened dimensions. A snowflake normalizes dimensions to share hierarchies; joins trade query cost against duplication.
### Choosing a representation

Choose documents for co-read, co-updated aggregates. Prefer relations for shared, independently evolving records and complex joins.

## Graph data

Use graphs when relationships are first-class and path traversal is common.
### Property graphs

Nodes and directed edges can both have properties. A route edge can have a line name and travel time separately from its station nodes.
### Pattern query

A pattern language such as Cypher lets you specify paths rather than explicit loops. Constrain labels, hop length, and direction to avoid unexpectedly large search spaces.
### Recursive SQL

A recursive CTE alternates a seed query with an expanding step. For reachability use deduplication or a visited set to prevent cycles from growing forever.
### Triples and SPARQL

Subject-predicate-object facts support typed vocabulary across datasets. Joining on shared variables combines triple patterns; multiple facts are not automatically a uniqueness constraint.
### Recursive rules

Datalog computes consequences of facts and rules. A reachability rule grows the solution until no new facts can be derived; safe finite domains yield termination for the positive subset.

## Graph-shaped APIs

GraphQL lets clients select fields from a typed API schema. It does not prescribe graph storage or automatically fix the N+1 fetch problem.

## Event histories and separate query models

Event sourcing makes domain changes authoritative records; CQRS separates read representation from command handling, even if the command side is not event sourced. Version event meaning, not just field names.

## Tabular and array models

DataFrames align labeled columns for analytics; matrices and tensors emphasize dimensions and numeric operations. Null handling, mixed types, and label alignment differ from dense arrays.

## Takeaway

Prefer the model that preserves invariants and matches the dominant access pattern; represent history deliberately.

## Check yourself

If a ticket stores a snapshot of the departure board, should rename of the train rewrite historical ticket data? Answer: no if the snapshot represents what the purchaser saw.

## Paired lab

Traverse relationships with a cycle and duplicate edges. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/03-models.py)
- [Rust source](../examples/rust/03-models.rs)
