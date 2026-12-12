# 3. Data Models and Query Languages

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch03.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After this chapter you should be able to:

- Compare the relational and document models: impedance mismatch, schema-on-read versus schema-on-write, data locality, and support for joins.
- Normalise a flat table into related tables, explain the anomalies this removes, and decide when deliberate denormalisation is right.
- Recognise one-to-many, many-to-one and many-to-many relationships and choose a representation for each; design a star or snowflake schema for analytics.
- Model data as a property graph or as triples, and write the same recursive query in Cypher, recursive SQL (run here with SQLite), SPARQL and Datalog, evaluating the Datalog rules by hand.
- Explain what GraphQL is and is not, how event sourcing and CQRS separate writes from reads, and when DataFrames and arrays are the natural model.

A **data model** is the abstraction an application uses to represent its data, and it shapes what is easy and what is awkward. Applications are built by layering models: application objects on top of a general-purpose model (tables, documents, graphs), which the database represents as bytes on disk (Chapter 4). Model how data changes and how it is queried, not just the syntax of the API returning it.

A recurring theme is **declarative versus imperative** querying. In an imperative language you write the steps (loop over records, follow pointers, keep a visited set). In a declarative language (SQL, Cypher, SPARQL, Datalog) you describe the *pattern* of the result, and the query optimiser chooses indexes, join order and parallelism. Declarative queries are shorter, can be optimised without changing the query, and parallelise more easily.

## Relations and documents

The **relational model** organises data into relations (tables), each an unordered collection of tuples (rows), and lets you combine them with joins. The **document model** stores self-contained records, typically JSON, that can nest lists and objects. Both are general-purpose; their strengths differ.

### Objects and relations

Application code is usually object-oriented, and an awkward translation layer is needed between objects and rows. This disconnect is called the **impedance mismatch**. **Object-relational mapping (ORM)** frameworks (such as Hibernate, ActiveRecord, SQLAlchemy) reduce the boilerplate, but they have problems of their own: they can generate inefficient queries, most notably the **N+1 query problem** (load a list of N items with one query, then issue one more query per item to fetch a related record, N+1 round trips in total, instead of one join), and they hide what the database is doing.

A document fits a **tree-shaped**, self-contained structure, such as a recipe:

```json
{
  "title": "Lentil soup",
  "serves": 4,
  "ingredients": [
    {"ingredient_id": "ing:lentil", "qty_g": 250},
    {"ingredient_id": "ing:onion",  "qty_g": 150}
  ],
  "steps": ["Rinse lentils", "Soften onion", "Simmer 25 min"],
  "tags": ["vegan", "soup"]
}
```

Advantages of the document representation here:

- **Locality.** The whole recipe is stored together, so one read fetches everything. In a normalised relational schema the same data spans `recipes`, `recipe_ingredients`, `steps` and `recipe_tags`, needing several queries or joins.
- **Less impedance mismatch** for code that reads and writes the whole aggregate at once.
- **Schema flexibility** (see below).

Disadvantages: locality only helps when you need most of the document; updating one field typically rewrites the whole document, so keep documents small. References between documents need joins, which some document databases support weakly. In the relational model, by contrast, parent and child rows can carry independent constraints and be queried without loading the whole aggregate (for example "all recipes that use onions").

**Schema-on-read versus schema-on-write.** Document databases are often called "schemaless", but code that reads the data assumes some structure, so there is an implicit schema.

- *Schema-on-write* (relational): the schema is explicit and the database enforces it on every write. Changing the structure is a migration.
- *Schema-on-read* (document): the structure is interpreted when the data is read. Old and new formats coexist and the application handles both.

Example: splitting a full name to store a first name. The schema-on-write migration, verified in SQLite:

```sql
ALTER TABLE users ADD COLUMN first_name TEXT;
UPDATE users SET first_name = substr(name, 1, instr(name, ' ') - 1);
-- rows ('Grace Hopper') and ('Alan Turing') get first_name 'Grace' and 'Alan'
```

The schema-on-read equivalent puts the logic in application code:

```python
def first_name(user):
    if "first_name" in user:            # documents written by new code
        return user["first_name"]
    return user["name"].split(" ")[0]   # old documents: derive on read
```

Schema-on-read suits heterogeneous data (many types of objects, or structure decided by external systems). Schema-on-write documents and enforces structure, which helps when all records really should look the same.

**Convergence.** The models have borrowed from each other. Relational databases support JSON columns and functions (PostgreSQL, MySQL, SQLite), and some document databases support joins and schema validation. In SQLite, for example:

```sql
SELECT json_extract(doc, '$.title'), json_array_length(doc, '$.steps') FROM recipes;
-- ('Lentil soup', 3)
SELECT j.value FROM recipes r, json_each(r.doc, '$.tags') j;
-- 'vegan', 'soup'
```

### Normal forms, duplication, joins

**Normalisation** means storing each fact once and referring to it by an identifier. The key question is whether to store a human-meaningful value (like "North-West") everywhere it is used, or store an **ID** that points to one copy. An ID has no meaning to humans, so it never needs to change; the meaningful text is stored once, and renaming it is one update. Duplicated text must be updated everywhere, and copies drift apart if one update is missed.

#### Worked example 1: normalising an order table

Start with one flat table (key: order_id + product):

| order_id | customer | region | product | qty | unit_price | list_price |
|---|---|---|---|---|---|---|
| 1000 | Ines | North-West | Kettle | 1 | 35.00 | 35.00 |
| 1000 | Ines | North-West | Mug | 2 | 8.00 | 8.00 |
| 1001 | Omar | North-West | Mug | 4 | 7.50 | 8.00 |
| 1002 | Pia | South | Kettle | 1 | 35.00 | 35.00 |
| 1003 | Ines | North-West | Mug | 1 | 8.00 | 8.00 |

Anomalies:

- **Update anomaly**: renaming the region "North-West" to "Northwest" must change 4 rows; missing one leaves inconsistent data.
- **Insertion anomaly**: you cannot record a new region, customer or product until it appears in an order.
- **Deletion anomaly**: deleting order 1002 (Pia's only order) also deletes the only record that Pia exists and lives in "South".

Normal forms (standard definitions, companion material):

- **1NF**: every column holds a single atomic value (no lists inside a cell). The table above is in 1NF.
- **2NF**: 1NF, and no non-key column depends on only *part* of a composite key. Here `customer` depends on `order_id` alone, and `list_price` on `product` alone, so 2NF is violated.
- **3NF**: 2NF, and no non-key column depends on another non-key column (no transitive dependency). `region` depends on `customer`, which depends on `order_id`: violated.

Normalised schema:

```sql
CREATE TABLE regions   (region_id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE customers (customer_id INTEGER PRIMARY KEY, name TEXT NOT NULL,
                        region_id INTEGER NOT NULL REFERENCES regions(region_id));
CREATE TABLE products  (product_id INTEGER PRIMARY KEY, name TEXT NOT NULL,
                        list_price_cents INTEGER NOT NULL);
CREATE TABLE orders    (order_id INTEGER PRIMARY KEY,
                        customer_id INTEGER NOT NULL REFERENCES customers(customer_id),
                        ship_to TEXT NOT NULL);
CREATE TABLE order_lines (order_id INTEGER REFERENCES orders(order_id),
                          product_id INTEGER REFERENCES products(product_id),
                          qty INTEGER NOT NULL,
                          unit_price_cents INTEGER NOT NULL,   -- price actually charged
                          PRIMARY KEY (order_id, product_id));
```

Two deliberate "duplications" remain, and they are correct, because they record *different facts*:

- `order_lines.unit_price_cents` is the price at the moment of sale (Omar paid 7.50 during a promotion). `products.list_price_cents` is today's price. Changing the list price must not rewrite history.
- `orders.ship_to` copies the address used for that shipment; if the customer moves later, the old order must still show where it was sent.

Reconstructing the flat view with joins, then renaming the region once (run in SQLite):

```sql
SELECT o.order_id, c.name, r.name, p.name, l.qty, l.unit_price_cents
FROM order_lines l
JOIN orders o    USING (order_id)
JOIN customers c USING (customer_id)
JOIN regions r   USING (region_id)
JOIN products p  USING (product_id)
ORDER BY o.order_id, p.name;
-- (1000,'Ines','North-West','Kettle',1,3500) (1000,'Ines','North-West','Mug',2,800)
-- (1001,'Omar','North-West','Mug',4,750) (1002,'Pia','South','Kettle',1,3500)
-- (1003,'Ines','North-West','Mug',1,800)

UPDATE regions SET name = 'Northwest' WHERE region_id = 1;   -- one row changes

SELECT r.name, SUM(l.qty * l.unit_price_cents)
FROM order_lines l JOIN orders USING (order_id) JOIN customers USING (customer_id)
JOIN regions r USING (region_id) GROUP BY r.name ORDER BY r.name;
-- ('Northwest', 8900) ('South', 3500)
```

Check: Northwest revenue = 3,500 + 2 × 800 + 4 × 750 + 800 = 3,500 + 1,600 + 3,000 + 800 = 8,900 cents.

**Denormalisation** is the deliberate reverse: store a copy of data where it is read, to avoid joins. Typical cases: a materialised timeline that embeds author names (Chapter 2), a `follower_count` column, a search index. Trade-off:

| | Normalised | Denormalised |
|---|---|---|
| Writes | Fast, one place to update | Slower, every copy must be updated |
| Reads | Need joins (more work per read) | Fast, data already together |
| Consistency risk | Low | Copies can disagree; need a process to keep them in sync |
| Typical home | OLTP system of record | Read-optimised caches, warehouses, derived views |

Rule of thumb: normalise the system of record; denormalise in *derived* data (Chapter 1) that can be recomputed from it.

### Relationship cardinality

- **One-to-many**: one recipe has many steps; one user has many positions held. Tree-structured, and the many side belongs to the one side. Documents represent this naturally by nesting (the JSON tree); relational models use a child table with a foreign key.
- **Many-to-one**: many recipes use the ingredient "onion"; many customers live in one region. This needs a reference to a shared entity (by ID), and reading it needs a join. Documents support this poorly: either duplicate the shared data (with the update anomaly) or store an ID and join in application code or with the database's join feature.
- **Many-to-many**: recipes ↔ tags, students ↔ courses, authors ↔ books. Relationally, a **link (junction) table** with two foreign keys:

```sql
CREATE TABLE recipe_tags (recipe_id INTEGER REFERENCES recipes(id),
                          tag_id    INTEGER REFERENCES tags(id),
                          PRIMARY KEY (recipe_id, tag_id));
```

  In a document model you might embed tag IDs in each recipe and also keep a list of recipes per tag, but then you must maintain *both* representations and decide which is authoritative; one secondary index on the embedded field is usually better. When many-to-many relationships dominate and are traversed in long chains, a graph model becomes attractive.

Historically, the hierarchical model (IBM's IMS, 1960s) handled one-to-many well and many-to-many badly, which motivated the relational and network (CODASYL) models; the relational model won because its query optimiser chose access paths automatically, while CODASYL programmers navigated pointers by hand. Today's document databases resemble the hierarchical model in storing nested records, but use IDs (like foreign keys) for references.

### Analytical dimensions

Warehouses (Chapter 1) commonly use a **star schema** (dimensional modelling):

- A central **fact table**: one row per event (a sale, a page view, a payment). It is usually very large and narrow, with numeric measures (quantity, price) and foreign keys to dimensions.
- **Dimension tables** describe the who, what, where, when, how and why of each event: date, product, store, customer, promotion. Dates are usually a dimension too, so you can query by weekday, holiday or fiscal quarter.

A **snowflake schema** further normalises dimensions into sub-dimensions (product → category, product → brand). It saves duplication and keeps hierarchies consistent, at the price of more joins; analysts often prefer the simpler star. Some modern warehouses go further and use **one big table (OBT)**: the dimensions are folded into the fact table, which columnar compression makes affordable.

#### Worked example 2: a star schema query

```sql
CREATE TABLE dim_date    (date_key INTEGER PRIMARY KEY, iso TEXT, weekday TEXT, is_weekend INTEGER);
CREATE TABLE dim_product (product_key INTEGER PRIMARY KEY, sku TEXT, name TEXT, category TEXT, brand TEXT);
CREATE TABLE dim_store   (store_key INTEGER PRIMARY KEY, city TEXT, country TEXT);
CREATE TABLE fact_sales  (date_key INTEGER REFERENCES dim_date, product_key INTEGER REFERENCES dim_product,
                          store_key INTEGER REFERENCES dim_store, qty INTEGER, net_cents INTEGER);
INSERT INTO dim_date VALUES (20261205,'2026-12-05','Sat',1), (20261206,'2026-12-06','Sun',1),
                            (20261207,'2026-12-07','Mon',0);
INSERT INTO dim_product VALUES (1,'K-1','Kettle','Kitchen','Brewly'), (2,'M-1','Mug','Kitchen','Brewly'),
                               (3,'L-1','Lamp','Lighting','Glo');
INSERT INTO dim_store VALUES (1,'Lyon','FR'), (2,'Graz','AT');
INSERT INTO fact_sales VALUES
  (20261205,1,1,2,7000), (20261205,3,2,1,4500), (20261206,2,1,6,4800),
  (20261207,1,2,1,3500), (20261207,3,1,3,13500), (20261206,3,2,2,9000);

-- Weekend units and revenue by category and country
SELECT p.category, s.country, SUM(f.qty) AS units, SUM(f.net_cents) / 100.0 AS revenue
FROM fact_sales f
JOIN dim_date d    ON d.date_key = f.date_key
JOIN dim_product p ON p.product_key = f.product_key
JOIN dim_store s   ON s.store_key = f.store_key
WHERE d.is_weekend = 1
GROUP BY p.category, s.country
ORDER BY p.category, s.country;
-- ('Kitchen', 'FR', 8, 118.0)
-- ('Lighting', 'AT', 3, 135.0)
```

Check by hand: weekend rows are the four dated 5 and 6 December. Kitchen in FR: kettles (2 units, 70.00) + mugs (6 units, 48.00) = 8 units, 118.00. Lighting in AT: 1 lamp (45.00) + 2 lamps (90.00) = 3 units, 135.00. The Monday rows (Kettle in AT, Lamp in FR) are excluded.

The snowflake variant would replace `category TEXT, brand TEXT` with `category_key` and `brand_key` pointing to `dim_category(category_key, name, department)` and `dim_brand(brand_key, name, owner)`, adding one join per level.

### Choosing a representation

| Criterion | Prefer documents | Prefer relational |
|---|---|---|
| Data shape | Self-contained tree, loaded and saved as a whole | Many entities referenced from many places |
| Relationships | Mostly one-to-many | Many-to-one and many-to-many |
| Schema | Heterogeneous or externally defined | Uniform, worth enforcing |
| Queries | By document ID, whole aggregate | Ad hoc, across entities, aggregations, joins |
| Updates | Whole document, small documents | Individual fields of shared records |

Choose documents for co-read, co-updated aggregates. Prefer relations for shared, independently evolving records and complex joins. Many systems use both: a relational system of record with JSON columns for the flexible parts.

## Graph data

Use graphs when relationships are first-class and path traversal is common: social graphs, road and rail networks, web links, fraud rings, knowledge graphs, dependency graphs. A graph has **vertices** (nodes, entities) and **edges** (relationships, arcs). Vertices need not be all of one type: one graph can hold people, places, events and posts, which is a strength over tables.

The running example in these notes is a small transit network. Stations are located in districts, districts in boroughs or cities (the hierarchy depth varies), and stations are connected by line segments:

```text
Hierarchy (LOCATED_IN):              Line segments (CONNECTS):
  Old Town → Centre → Northport        Harbor –Red 3– Market –Red 4– Museum –Red 9– Uni –Red 5– Mill
  Docks → Northport                    Harbor –Blue 10– Airport
  Airfield → Northport
  Campus → Southby                   Stations: Harbor, Market in Docks; Museum in Old Town;
  Riverside → Southby                  Airport in Airfield; Uni in Campus; Mill in Riverside
```

The question used throughout: **which stations located (at any depth) in Northport can be reached from Mill using only the Red line?** Answer, derived four ways below: Harbor, Market, Museum.

### Property graphs

In the **property graph** model (Neo4j, Memgraph, Amazon Neptune, and others):

- Each **vertex** has a unique identifier, a **label** (type, such as `Station`), a set of outgoing and incoming edges, and a collection of **properties** (key-value pairs).
- Each **edge** has a unique identifier, a **tail** vertex (where it starts), a **head** vertex (where it ends), a **label** describing the relationship, and properties of its own.

Edge properties matter: a `CONNECTS` edge carries `line: 'Red'` and `minutes: 3`, separately from the station nodes. Any vertex can connect to any other; given a vertex you can efficiently find its incoming and outgoing edges (traverse in both directions); different labels let one graph hold many kinds of relationship. Graphs are good for **evolvability**: adding a new kind of entity or relationship does not require changing a fixed schema.

A property graph can be stored in two relational tables (this schema is used for the recursive SQL below):

```sql
CREATE TABLE vertices (id INTEGER PRIMARY KEY, label TEXT NOT NULL, name TEXT NOT NULL);
CREATE TABLE edges (
  id INTEGER PRIMARY KEY,
  tail INTEGER NOT NULL REFERENCES vertices(id),
  head INTEGER NOT NULL REFERENCES vertices(id),
  label TEXT NOT NULL,
  line TEXT, minutes INTEGER);
CREATE INDEX edges_tail ON edges(tail, label);   -- outgoing edges of a vertex
CREATE INDEX edges_head ON edges(head, label);   -- incoming edges of a vertex
```

### Pattern query

**Cypher** (originally from Neo4j; the ISO standard GQL is closely related) describes graph patterns with ASCII art: `(a)-[:LABEL]->(b)` means an edge labelled `LABEL` from a to b. Creating part of the example graph:

```cypher
CREATE (np:City {name: 'Northport'}), (ce:Borough {name: 'Centre'}),
       (ot:District {name: 'Old Town'}), (dk:District {name: 'Docks'}),
       (mu:Station {name: 'Museum'}), (ma:Station {name: 'Market'}),
       (ce)-[:LOCATED_IN]->(np), (ot)-[:LOCATED_IN]->(ce), (dk)-[:LOCATED_IN]->(np),
       (mu)-[:LOCATED_IN]->(ot), (ma)-[:LOCATED_IN]->(dk),
       (ma)-[:CONNECTS {line: 'Red', minutes: 4}]->(mu)
```

The query:

```cypher
MATCH (start:Station {name: 'Mill'})-[:CONNECTS*1.. {line: 'Red'}]-(s:Station),
      (s)-[:LOCATED_IN*1..]->(:City {name: 'Northport'})
RETURN DISTINCT s.name
```

Reading it: start at the station named Mill; follow one or more `CONNECTS` edges, every one of which has `line = 'Red'`, in either direction (no arrowhead, because a segment can be ridden both ways); call the station reached `s`; from `s`, follow one or more `LOCATED_IN` edges outward until reaching the city Northport. `*1..` is a **variable-length path**: we do not know in advance whether a station is 2 or 3 levels below its city, which is exactly what makes this awkward in plain SQL.

Constrain labels, hop length (`*1..5`) and direction to avoid unexpectedly large search spaces: an unbounded pattern on a densely connected graph can explode. Cypher's default matching does not reuse the same edge twice within one path, which keeps variable-length matches finite. (The Cypher here was not executed, because no graph database was available; the same logic is verified below with SQLite and Python.)

### Recursive SQL

SQL can express variable-length traversal with a **recursive common table expression** (`WITH RECURSIVE`, in the SQL:1999 standard and supported by PostgreSQL, SQLite, MySQL 8 and others). A recursive CTE has a **seed** (anchor) query, then `UNION`, then a **recursive step** that refers to the CTE itself. The engine evaluates the seed, then repeatedly applies the step to the rows produced in the previous round, until a round produces no new rows.

#### Worked example 3: the transit query in SQLite

Using the `vertices`/`edges` tables above, filled with the example network (12 `LOCATED_IN` edges, 5 `CONNECTS` edges):

```sql
WITH RECURSIVE
  in_northport(vid) AS (            -- every vertex located, at any depth, in Northport
      SELECT id FROM vertices WHERE label = 'City' AND name = 'Northport'
    UNION
      SELECT e.tail FROM edges e JOIN in_northport n ON e.head = n.vid
      WHERE e.label = 'LOCATED_IN'
  ),
  red(a, b) AS (                    -- Red segments usable in both directions
      SELECT tail, head FROM edges WHERE label = 'CONNECTS' AND line = 'Red'
    UNION
      SELECT head, tail FROM edges WHERE label = 'CONNECTS' AND line = 'Red'
  ),
  reach(vid) AS (                   -- stations reachable from Mill on the Red line
      SELECT r.b FROM red r JOIN vertices v ON r.a = v.id
      WHERE v.label = 'Station' AND v.name = 'Mill'
    UNION
      SELECT r.b FROM red r JOIN reach ON r.a = reach.vid
  )
SELECT v.name FROM vertices v
WHERE v.label = 'Station'
  AND v.id IN (SELECT vid FROM reach)
  AND v.id IN (SELECT vid FROM in_northport)
ORDER BY v.name;
```

Run with Python's `sqlite3` (SQLite 3.45), this returns `Harbor, Market, Museum`. Step by step:

```text
in_northport  seed: {Northport}
              round 1 (things directly in Northport): Centre, Docks, Airfield
              round 2: Old Town (in Centre), Harbor, Market (in Docks), Airport (in Airfield)
              round 3: Museum (in Old Town)
              round 4: nothing new → stop. Result: 9 vertices.
reach         seed (neighbours of Mill): {Uni}
              round 1: Museum, Mill        round 2: Market
              round 3: Harbor              round 4: nothing new → stop
answer        reach ∩ in_northport ∩ stations = {Harbor, Market, Museum}
```

Why `UNION` and not `UNION ALL`: the Red edges are used in both directions, so the graph has cycles (Mill → Uni → Mill → ...). `UNION` discards rows already produced, which acts as the visited set and makes the recursion terminate. With `UNION ALL` the CTE would keep producing the same stations forever. Note also that Mill itself appears in `reach` (via Uni and back); it is removed only because it is not in Northport.

Compare lengths: the Cypher query is 3 lines; the SQL is about 25. Both are declarative, but SQL was not designed around variable-length paths.

### Triples and SPARQL

In a **triple store** all information is stored as three-part statements **(subject, predicate, object)**, for example `(:harbor, :red, :market)`. The subject is a vertex; the object is either another vertex (then the triple is an edge, with the predicate as its label) or a primitive value (then the predicate and object are a property, like `(:harbor, :name, "Harbor")`). **RDF** (Resource Description Framework) is the standard data model for this, from the Semantic Web effort, which uses URIs as names so that datasets from different publishers can be combined without name clashes. Here is the example in **Turtle** syntax:

```turtle
@prefix : <urn:example:> .
:northport a :City ; :name "Northport" .
:southby   a :City ; :name "Southby" .
:centre    a :Borough  ; :name "Centre"    ; :locatedIn :northport .
:docks     a :District ; :name "Docks"     ; :locatedIn :northport .
:oldTown   a :District ; :name "Old Town"  ; :locatedIn :centre .
:airfield  a :District ; :name "Airfield"  ; :locatedIn :northport .
:campus    a :District ; :name "Campus"    ; :locatedIn :southby .
:riverside a :District ; :name "Riverside" ; :locatedIn :southby .
:harbor  a :Station ; :name "Harbor"  ; :locatedIn :docks ; :red :market ; :blue :airport .
:market  a :Station ; :name "Market"  ; :locatedIn :docks ; :red :museum .
:museum  a :Station ; :name "Museum"  ; :locatedIn :oldTown ; :red :uni .
:airport a :Station ; :name "Airport" ; :locatedIn :airfield .
:uni     a :Station ; :name "Uni"     ; :locatedIn :campus ; :red :mill .
:mill    a :Station ; :name "Mill"    ; :locatedIn :riverside .
```

(`a` abbreviates `rdf:type`; `;` repeats the subject.) Notice that the travel minutes disappeared: a triple cannot carry properties of its own. To keep them you would make each segment a node, for example `:seg1 :from :harbor ; :to :market ; :line :red ; :minutes 3`, or use extensions that allow statements about triples. This is a real modelling difference from property graphs.

**SPARQL** is the query language for RDF:

```sparql
PREFIX : <urn:example:>
SELECT DISTINCT ?name WHERE {
  ?start   :name "Mill" .
  ?start   (:red|^:red)+ ?station .
  ?station a :Station ;
           :locatedIn+ ?city ;
           :name ?name .
  ?city    :name "Northport" .
}
```

`(:red|^:red)+` is a **property path**: one or more steps along `:red` forwards or backwards (`^` inverts a predicate, `|` is alternation); `:locatedIn+` follows the hierarchy to any depth. Each line is a **triple pattern**; patterns sharing a variable are joined on it (all occurrences of `?station` must bind to the same node). Evaluated by hand: `?start` = `:mill`; the Red closure from Mill is {Uni, Museum, Market, Harbor, Mill}; of these, Museum (Old Town → Centre → Northport), Market and Harbor (Docks → Northport) have a `:locatedIn+` path to a node named "Northport". Result: Harbor, Market, Museum. (No SPARQL engine was available; a Python simulation of the same triple patterns gave the same result.) Note that RDF facts are just statements: two `:name` triples for one subject are both true, and nothing enforces uniqueness unless you add a schema or validation layer.

### Recursive rules

**Datalog** is a much older language (a subset of Prolog) that underlies some modern systems (for example Datomic, and some static-analysis and security-policy engines). Data are **facts** `predicate(arg1, arg2, ...)`; queries are **rules** that derive new facts. Rule syntax: `head :- body1, body2.` means "head is true if all body atoms are true". Identifiers starting with an upper-case letter are variables.

```prolog
% Facts
within(old_town, centre).   within(centre, northport).  within(docks, northport).
within(airfield, northport). within(campus, southby).   within(riverside, southby).
within(harbor, docks).      within(market, docks).      within(museum, old_town).
within(airport, airfield).  within(uni, campus).        within(mill, riverside).
connects(harbor, market, red).  connects(market, museum, red).
connects(museum, uni, red).     connects(uni, mill, red).
connects(harbor, airport, blue).

% Rules
in_city(X, C) :- within(X, C).                    % rule 1
in_city(X, C) :- within(X, Y), in_city(Y, C).     % rule 2 (recursive)
red(X, Y)     :- connects(X, Y, red).             % rule 3
red(X, Y)     :- connects(Y, X, red).             % rule 4
reach(X, Y)   :- red(X, Y).                       % rule 5
reach(X, Y)   :- reach(X, Z), red(Z, Y).          % rule 6 (recursive)
answer(S)     :- reach(mill, S), in_city(S, northport).
```

The meaning of a Datalog program is the **least fixed point**: start from the facts, apply every rule to everything known so far, add any new facts, and repeat until a round adds nothing. Because rules only add facts and there are finitely many constants, the set grows monotonically and must stop (a finite domain guarantees termination for this positive, negation-free subset; adding negation needs extra rules such as stratification).

#### Worked example 4: evaluating the rules by hand

Round by round (semi-naive evaluation: each round only joins with facts that were new in the previous round):

```text
in_city
  round 1 (rule 1): copies all 12 within facts, e.g. in_city(docks, northport), in_city(museum, old_town)
  round 2 (rule 2): within(X,Y) joined with round-1 facts in_city(Y,C):
      in_city(harbor, northport)   via within(harbor, docks),    in_city(docks, northport)
      in_city(market, northport)   via within(market, docks),    in_city(docks, northport)
      in_city(airport, northport)  via within(airport, airfield), in_city(airfield, northport)
      in_city(old_town, northport) via within(old_town, centre), in_city(centre, northport)
      in_city(museum, centre)      via within(museum, old_town), in_city(old_town, centre)
      in_city(uni, southby), in_city(mill, southby)               (7 new facts)
  round 3: in_city(museum, northport) via within(museum, old_town), in_city(old_town, northport)
  round 4: nothing new → fixed point (20 in_city facts)

red (rules 3-4): 8 facts, each Red segment in both directions; the Blue segment is ignored.

reach, showing only facts with X = mill:
  round 1 (rule 5): reach(mill, uni)
  round 2 (rule 6): reach(mill, museum) via red(uni, museum); reach(mill, mill) via red(uni, mill)
  round 3: reach(mill, market) via red(museum, market)
  round 4: reach(mill, harbor) via red(market, harbor)
  round 5: nothing new → fixed point

answer(S): reach(mill, S) for S ∈ {uni, museum, mill, market, harbor},
           filtered by in_city(S, northport): museum ✓, market ✓, harbor ✓, uni ✗ (southby), mill ✗
  → answer(harbor), answer(market), answer(museum)
```

The same naive iteration, coded in Python, produced exactly these rounds: 7 new `in_city` facts in round 2, 1 in round 3, none in round 4, and the answer {harbor, market, museum}. Datalog's style is to build complex queries from small named rules that can be reused (rule `in_city` serves any city), much as functions are composed in a program.

## Graph-shaped APIs

**GraphQL** is a query language for APIs, designed so that a client (a web or mobile front end) can request exactly the fields it needs in one round trip. The server publishes a typed schema, and the client writes a query whose shape mirrors the JSON response:

```graphql
query {
  station(name: "Mill") {
    name
    lines {
      name
      nextDepartures(limit: 2) {
        time
        destination { name }
      }
    }
  }
}
```

The response has the same nesting: a station with its name, a list of lines, each with two departures, each with a destination name. Points to know:

- GraphQL does **not** prescribe graph storage. The server implements a **resolver** for each field, which can fetch from a relational database, a document store, or other services.
- Responses are often denormalised (the same destination name can appear many times), which suits rendering the UI.
- Naive resolvers cause the **N+1 problem**: resolving `destination` separately for each of N departures issues N extra lookups. The standard fix is batching per request (the DataLoader pattern) so the N lookups become one `WHERE id IN (...)` query. GraphQL does not fix this automatically.
- To protect the server, GraphQL is deliberately restrictive: clients can only use the fields and arguments the schema exposes, there is no arbitrary recursion or ad hoc filtering like SQL, and production servers typically limit query depth and cost and allow only pre-registered queries for untrusted clients.
- Writes are expressed as **mutations**, and **subscriptions** push updates to clients.

## Event histories and separate query models

**Event sourcing** makes the authoritative record an append-only log of **events**: immutable facts about what happened, in the past tense (`CopyLent`, not `SetCopyStatus`). The current state is not stored as the source of truth; it is **derived** by replaying (folding over) the events. **CQRS** (command query responsibility segregation) separates the write side, which validates commands and appends events, from one or more read-optimised **materialised views** (read models) built from those events. CQRS can be used even if the command side is not event sourced.

#### Worked example 5: a library's event log and two read models

```python
events = [
    {"seq": 1, "type": "CopyAcquired", "copy": "c1", "title": "Dune"},
    {"seq": 2, "type": "CopyAcquired", "copy": "c2", "title": "Dune"},
    {"seq": 3, "type": "CopyAcquired", "copy": "c3", "title": "Emma"},
    {"seq": 4, "type": "CopyLent",     "copy": "c1", "member": "m7"},
    {"seq": 5, "type": "CopyLent",     "copy": "c3", "member": "m7"},
    {"seq": 6, "type": "CopyReturned", "copy": "c1"},
    {"seq": 7, "type": "CopyLent",     "copy": "c2", "member": "m9"},
    {"seq": 8, "type": "CopyLost",     "copy": "c2"},
]

def availability(events):
    """Read model 1: available copies per title."""
    title_of, on_loan, avail = {}, set(), {}
    for e in events:
        c = e["copy"]
        if e["type"] == "CopyAcquired":
            title_of[c] = e["title"]; avail[e["title"]] = avail.get(e["title"], 0) + 1
        elif e["type"] == "CopyLent":
            on_loan.add(c); avail[title_of[c]] -= 1
        elif e["type"] == "CopyReturned":
            on_loan.discard(c); avail[title_of[c]] += 1
        elif e["type"] == "CopyLost":
            if c in on_loan: on_loan.discard(c)   # already counted as unavailable
            else: avail[title_of[c]] -= 1
    return avail

def loans_by_member(events):
    """Read model 2: which copies each member currently holds."""
    holder, out = {}, {}
    for e in events:
        c = e["copy"]
        if e["type"] == "CopyLent":
            holder[c] = e["member"]; out.setdefault(e["member"], set()).add(c)
        elif e["type"] in ("CopyReturned", "CopyLost") and c in holder:
            out[holder.pop(c)].discard(c)
    return {m: sorted(cs) for m, cs in out.items()}

print(availability(events))       # {'Dune': 1, 'Emma': 0}
print(loans_by_member(events))    # {'m7': ['c3'], 'm9': []}
print(availability(events[:3]))   # {'Dune': 2, 'Emma': 1}  (state "as of" event 3)
```

Trace for Dune: +1 (c1), +1 (c2) = 2; c1 lent → 1; c1 returned → 2; c2 lent → 1; c2 lost while on loan → stays 1. The outputs shown were produced by running the code.

Benefits: the log is a complete audit trail; you can reconstruct the state at any past point (`events[:3]`); new read models can be built later by replaying the full history; bugs in a view are fixed by fixing the code and rebuilding; events capture user intent better than overwritten rows. Costs and rules:

- Replays must be **deterministic**; anything external (exchange rates, the current time) must be recorded in the event, not looked up during replay.
- **Version event meaning, not just field names**: old events stay in the log forever, so code must keep understanding every past format (Chapter 5).
- Read models are eventually consistent with the log (a reader may not yet see their own write).
- Deleting personal data from an immutable log is hard (crypto-shredding, Chapter 1).
- For long histories, snapshots of state avoid replaying from the beginning.

This idea returns at full strength in Chapters 12 and 13 (logs, change data capture, derived views).

## Tabular and array models

**DataFrames** (R, pandas, Polars, Spark DataFrames) are the data model of data science: a table of labelled columns, each with one type, manipulated through operations such as filter, group-by, join and pivot. They resemble relations but are typically held in memory, have an order, and are used with imperative, step-by-step code. **Arrays, matrices and tensors** (NumPy, ML frameworks, array databases for scientific data) emphasise dimensions and numeric operations.

A frequent transformation turns relational-style rows into a matrix for machine learning:

```python
import pandas as pd
ratings = pd.DataFrame({"user":  ["u1", "u1", "u2", "u3", "u3", "u3"],
                        "film":  ["Alien", "Brazil", "Alien", "Alien", "Brazil", "Coco"],
                        "stars": [5, 3, 4, 2, 5, 4]})
m = ratings.pivot_table(index="user", columns="film", values="stars")
print(m)
# film  Alien  Brazil  Coco
# user
# u1      5.0     3.0   NaN
# u2      4.0     NaN   NaN
# u3      2.0     5.0   4.0
print(m.mean())          # Alien 3.666667, Brazil 4.0, Coco 4.0  (NaN skipped)
M = m.fillna(0).to_numpy()
print(M @ M.T)           # user-user dot products: [[34, 20, 25], [20, 16, 8], [25, 8, 45]]
print(pd.get_dummies(pd.Series(["red", "blue", "red", "green"]), dtype=int))   # one-hot columns
```

(Verified with pandas and NumPy.) Things to notice: the pivot produced a column per film, which is natural for a matrix but would be a schema change in a relational table; missing ratings appear as `NaN`; and `fillna(0)` silently turns "not rated" into "rated zero", which changes the dot products and any model trained on them. Null handling, mixed types and label alignment (operations match rows by index label, not by position) are where DataFrames differ most from dense arrays and from SQL. One-hot encoding turns a categorical column into one 0/1 column per category, so that numeric algorithms can use it.

## Common mistakes / exam traps

- **"Schemaless means no schema."** There is always an implicit schema in the reading code; the question is whether it is enforced on write or interpreted on read.
- **Treating every copy as denormalisation.** A price-at-purchase or a shipping address on an order is a different fact (history), not a duplicate.
- **Storing meaningful text instead of IDs** for shared entities, then facing update anomalies when names change.
- **Embedding many-to-many in both directions** without deciding which side is authoritative.
- **Assuming documents always outperform joins.** Locality only helps if you read most of the document; updates rewrite the whole document.
- **Star vs snowflake confusion.** Star: denormalised dimensions around one fact table. Snowflake: dimensions further normalised into sub-dimensions.
- **Forgetting edge properties.** Property graphs put properties on edges; plain RDF triples cannot, so an edge with attributes becomes an intermediate node.
- **Unbounded variable-length patterns** on large graphs. Constrain labels, direction and length.
- **`UNION ALL` in a recursive CTE over a cyclic graph** never terminates; `UNION` (or an explicit visited set) is needed.
- **Datalog evaluated top-down like a loop.** Its meaning is the least fixed point of all rules; order of rules does not change the result.
- **"GraphQL is a graph database."** It is an API query language; storage is up to the resolvers, and it does not solve N+1 by itself.
- **Event sourcing with non-deterministic replay** (reading the clock or external services during replay).
- **`fillna(0)` on a ratings matrix**, conflating missing with zero.

## Takeaway

Prefer the model that preserves invariants and matches the dominant access pattern; represent history deliberately.

Cheat sheet:

```text
Impedance mismatch: objects vs rows; ORMs help but cause N+1 queries
Document: tree, locality, schema-on-read, weak joins | Relational: joins, schema-on-write, constraints
Normalise: one fact in one place, refer by ID; 1NF atomic, 2NF no partial dependency, 3NF no transitive
Anomalies of duplication: update, insertion, deletion
Denormalise derived data for fast reads; keep the system of record normalised
1:N → nest or child table | N:1 → reference by ID + join | M:N → link table (or graph)
Star: fact table (events, measures) + dimension tables | snowflake: normalised dimensions | OBT
Property graph: vertices and edges with labels + properties, traversal both directions
Cypher: (a)-[:REL*1..]->(b), declarative patterns, variable-length paths
Recursive CTE: seed UNION step, repeat until no new rows; UNION deduplicates (cycles)
RDF triple: (subject, predicate, object); SPARQL triple patterns join on shared variables;
            property paths p+, ^p, p|q; no properties on edges without an extra node
Datalog: facts + rules head :- body; least fixed point; terminates on finite positive programs
GraphQL: client picks fields from typed schema; resolvers; N+1 → batch; restricted by design
Event sourcing: immutable events are the truth; state = fold(events); deterministic replay
CQRS: separate write model from read models (views)
DataFrames: labelled columns, pivot, NaN semantics, alignment by label; arrays/tensors for numerics
```

## Check yourself

**1. (From the original notes.)** If a ticket stores a snapshot of the departure board, should a rename of the train rewrite historical ticket data?

**Solution.** No, if the snapshot represents what the purchaser saw. It is a historical fact about the moment of purchase, not a duplicate of the current train name, so the rename applies only to the current `trains` record (and to future tickets). If instead the ticket merely needs the current name, store the train's ID and join.

**2. (Normalisation.)** A table `enrolment(student_id, course_id, student_name, course_title, lecturer, lecturer_office, grade)` has key (student_id, course_id). Identify the 2NF and 3NF violations and give a 3NF decomposition.

**Solution.** 2NF violations (partial dependencies): `student_name` depends only on `student_id`; `course_title` and `lecturer` depend only on `course_id`. 3NF violation (transitive): `lecturer_office` depends on `lecturer`, which depends on `course_id`. Decomposition: `students(student_id, student_name)`, `lecturers(lecturer_id, name, office)`, `courses(course_id, title, lecturer_id)`, `enrolments(student_id, course_id, grade)`. Only `grade` depends on the whole key, so it stays in the enrolment table.

**3. (Document or relational.)** For each, choose a model and justify it: (a) a blog post with its comments, always displayed together; (b) an inventory system where products, warehouses and suppliers reference each other and are queried in many combinations; (c) event logs from many devices whose fields differ by firmware version.

**Solution.** (a) Document: one-to-many tree read as a whole, so locality wins (watch document size if comments grow without bound; you may cap embedded comments and page the rest). (b) Relational: many-to-one and many-to-many relationships, ad hoc joins, and constraints such as stock never negative. (c) Document or schema-on-read storage (or a JSON column): the structure is heterogeneous and decided by external firmware, so enforcing one schema on write would reject valid data.

**4. (Star schema.)** Using the star schema of worked example 2, write a query for total units sold per weekday name for the brand "Brewly", and compute the answer.

**Solution.**

```sql
SELECT d.weekday, SUM(f.qty) AS units
FROM fact_sales f
JOIN dim_date d    ON d.date_key = f.date_key
JOIN dim_product p ON p.product_key = f.product_key
WHERE p.brand = 'Brewly'
GROUP BY d.weekday
ORDER BY d.weekday;
```

Brewly products are the kettle (key 1) and the mug (key 2). Matching fact rows: Sat kettle 2, Sun mug 6, Mon kettle 1. Result: (Mon, 1), (Sat, 2), (Sun, 6), alphabetical by weekday name. (Checked in SQLite.)

**5. (Recursive SQL.)** In worked example 3, what changes if `UNION` in the `reach` CTE is replaced with `UNION ALL`? Then: if a new Red segment Airport–Mill is added, what does the query return?

**Solution.** With `UNION ALL`, rows already produced are not removed, so each round re-derives stations that were already reached (Mill → Uni → Mill → Uni ...); the cyclic graph makes the recursion run forever (or until a limit). `UNION` removes duplicates and so acts as a visited set. With the new segment, Airport becomes Red-reachable from Mill in one hop, and Airport is in Airfield, which is in Northport, so the answer becomes Airport, Harbor, Market, Museum.

**6. (Datalog by hand.)** Add the rule `two_stops(X, Y) :- red(X, Z), red(Z, Y), X != Y.` (a station exactly two Red segments away, excluding going back to the start). Which facts `two_stops(museum, Y)` are derived?

**Solution.** Red neighbours of Museum: Market and Uni (both directions). From Market, red neighbours are Harbor and Museum; from Uni, Museum and Mill. Candidates Y: Harbor, Museum, Museum, Mill. Excluding Y = Museum (X != Y): `two_stops(museum, harbor)` and `two_stops(museum, mill)`. Note the comparison `X != Y` is safe here because X and Y are already bound by the `red` atoms.

**7. (Triples.)** Express "the Blue segment from Harbor to Airport takes 10 minutes" in RDF, and explain why a property graph does not need the extra node.

**Solution.** One option: `:seg5 a :Segment ; :from :harbor ; :to :airport ; :line :blue ; :minutes 10 .` A plain triple `(:harbor, :blue, :airport)` has no place for the minutes, because a triple has exactly three parts and cannot itself be a subject without an extension. In a property graph the edge is a first-class object with its own properties, so `(:Station {name:'Harbor'})-[:CONNECTS {line:'Blue', minutes:10}]->(:Station {name:'Airport'})` stores it directly.

**8. (GraphQL and N+1.)** A GraphQL query asks for 50 posts, each with its author's name. Resolvers fetch one author per post. How many database queries run, how does batching change this, and what does GraphQL itself guarantee?

**Solution.** One query for the posts plus one per post for the author: 1 + 50 = 51 queries (the N+1 pattern). A per-request batching loader collects the 50 author IDs (fewer if authors repeat) and issues a single `SELECT ... WHERE id IN (...)`, so 2 queries in total. GraphQL only guarantees that the response shape matches the query and the schema; it says nothing about how resolvers fetch data, so efficiency is the server's job.

**9. (Event sourcing.)** Append the events `{"seq": 9, "type": "CopyReturned", "copy": "c3"}` and `{"seq": 10, "type": "CopyLent", "copy": "c3", "member": "m9"}` to worked example 5. What do both read models return? Why must the `CopyLost` handler check whether the copy was on loan?

**Solution.** c3 returned: Emma goes from 0 to 1, and m7's set loses c3. c3 lent to m9: Emma goes back to 0, m9 holds c3. Results: `availability` = {'Dune': 1, 'Emma': 0}; `loans_by_member` = {'m7': [], 'm9': ['c3']}. (Checked by running the code.) A copy on loan was already subtracted from availability when it was lent, so losing it must not subtract again; a copy lost from the shelf was still counted as available, so it must be subtracted. Without the check, Dune would wrongly drop to 0 at event 8.

## Paired lab

Traverse relationships with a cycle and duplicate edges. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/03-models.py)
- [Rust source](../examples/rust/03-models.rs)
