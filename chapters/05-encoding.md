# 5. Encoding and Evolution

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch05.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After working through this note you should be able to:

- Define encoding (serialization) and decoding, and state backward and forward compatibility precisely, including which one each party in a rolling upgrade needs.
- Explain why language-native serialization is risky and list the pitfalls of JSON, XML and CSV, including integers above 2⁵³ and binary data.
- Encode and decode a Protocol Buffers message byte by byte (field tags, wire types, varints, zigzag) and an Avro record (no tags, writer/reader schema resolution).
- Apply the schema evolution rules of Protobuf and Avro to decide whether a change (add, remove, rename, retype a field) is safe, and explain what a schema registry enforces.
- Trace how encoded data flows through databases, services (REST and RPC), durable workflows and message brokers, and name the compatibility and failure-handling problems of each, including retries and idempotency keys.

## Representations across boundaries
A wire format must survive version overlap, not only round-trip with itself.

Programs keep data **in memory** as objects, structs, lists, hash maps and pointers, optimised for CPU access. To write data to a file or send it over a network, it must be turned into a **self-contained sequence of bytes**. Translating in-memory data to bytes is **encoding** (also called serialization or marshalling); the reverse is **decoding** (deserialization, parsing, unmarshalling). Pointers mean nothing to another process, so an encoding must represent references by value or by identifier.

Why compatibility matters: applications change, and in a large system **old and new code run at the same time**:

- Server-side applications are deployed by a **rolling upgrade** (a few nodes at a time) so there is no downtime; during the rollout some nodes run version N and others N + 1.
- Client-side applications (mobile, desktop, browser tabs left open) are updated whenever the user chooses.
- Data written years ago is still stored and must still be readable.

Two definitions to learn exactly:

- **Backward compatibility**: *newer code can read data written by older code.* Usually easy: the new code's author knows the old format.
- **Forward compatibility**: *older code can read data written by newer code.* Harder: old code must ignore or preserve additions it does not understand.

Mnemonic: compatibility is named from the point of view of the **data**: backward = the data is from the past, forward = the data is from the future.

### Native serialization

Many languages have built-in serialization: Java's `java.io.Serializable`, Python's `pickle`, Ruby's `Marshal`, and similar libraries. They are convenient within one program but are a poor choice for data that crosses a boundary:

1. **Language lock-in.** The bytes are tied to one language (often one runtime version); another service in a different language cannot read them.
2. **Security.** To restore objects of arbitrary classes, the decoder must be able to instantiate arbitrary types and call their code. An attacker who controls the bytes can make the decoder run code of their choosing. This class of bug has caused many remote-code-execution vulnerabilities.
3. **Versioning is an afterthought.** Forward and backward compatibility are often unsupported or fragile (changing a class can break reading old data).
4. **Efficiency** is often poor (Java's built-in serialization is notorious for size and CPU cost).

#### Worked example 1: why unpickling untrusted bytes is code execution

```python
import pickle

class Innocent:
    def __reduce__(self):
        # Tells pickle: "to rebuild me, call print(...)". Any callable works,
        # e.g. os.system, which is why unpickling untrusted bytes is dangerous.
        return (print, ("code ran during unpickling!",))

payload = pickle.dumps(Innocent())
pickle.loads(payload)            # the receiver only meant to *read data*
```

Output: `code ran during unpickling!`. The payload is an instruction stream for the unpickler, not passive data. Rule: never decode language-native formats from untrusted sources; at service boundaries use a data-only format (JSON, Protobuf, Avro) with a defined schema and size limits.

### Text and binary representations

#### JSON, XML and CSV

Textual formats are human-readable and widely supported, which makes them the default for data interchange between organisations. Their pitfalls:

- **Numbers are ambiguous.** XML and CSV cannot distinguish a number from a string of digits without an external schema. JSON distinguishes strings from numbers, but not integers from floating-point, and specifies no precision. Many parsers (all JavaScript ones, by default) decode numbers as IEEE 754 doubles, which represent every integer exactly only up to 2⁵³ = 9,007,199,254,740,992. Larger IDs silently change. A common fix is to send large IDs as decimal strings as well as or instead of numbers.
- **Binary strings are not supported.** JSON and XML carry Unicode text, so binary data (images, hashes, keys) is usually Base64-encoded, which inflates it by a third (every 3 bytes become 4 characters) and needs an agreed convention.
- **Schemas are optional and complex.** XML Schema and JSON Schema exist and are powerful, but many JSON APIs have none, so the meaning of fields is hard-coded in each reader. JSON Schema's openness rules (`additionalProperties`) also interact with compatibility in subtle ways.
- **CSV has no schema at all**: the application defines what each column means; adding a column must be coordinated; quoting rules for commas, quotes and newlines in values are implemented inconsistently.
- **Floating point text round-trips can surprise**: `0.1 + 0.2` encodes as `0.30000000000000004`; money should be integers in minor units or decimal strings.

#### Worked example 2: a large integer through a float64 parser

```python
import json
big = 2**53 + 1
text = json.dumps({"order_id": big})
print(text)
print(json.loads(text)["order_id"])                      # Python: exact int
print(json.loads(text, parse_int=float)["order_id"])    # like a JS / float64 parser
print(int(float(big)), float(big) == float(big - 1))
print(json.dumps({"order_id": str(big)}))
print(0.1 + 0.2, json.dumps(0.1 + 0.2))
```

Output:

```text
{"order_id": 9007199254740993}
9007199254740993
9007199254740992.0
9007199254740992 True
{"order_id": "9007199254740993"}
0.30000000000000004 0.30000000000000004
```

Why: a double has a 53-bit significand. Between 2⁵³ and 2⁵⁴ the spacing between representable numbers is 2, so the odd number 2⁵³ + 1 rounds to its even neighbour 2⁵³. Python's own parser keeps arbitrary-precision ints, but a JavaScript consumer of the same JSON would see `...992`, a different order. Sending the ID as a string avoids the problem.

#### Binary encodings

For data used only inside an organisation, a compact, fast binary format is often worth it. Binary variants of JSON (MessagePack, CBOR, BSON) shrink data a little but, having no schema, must still include every field name in every record. Schema-based formats (Protocol Buffers, Apache Thrift, Apache Avro) go further: field names live in the schema, not in the data.

Sizes for the same record (computed in the worked examples below): `{"sensor":"t-7","count":300,"tags":["roof","north"]}` is 52 bytes of compact JSON (64 with `"note":null`), 21 bytes of Protobuf, 20 bytes of Avro.

### Numbered fields

**Protocol Buffers** (Protobuf, from Google) and **Thrift** (originally from Facebook) describe data with an interface definition language (IDL) in which every field has a **field number (tag)**. Code generators produce classes for many languages. The encoded data contains field numbers, not names.

#### The Protobuf wire format

Each field is encoded as a **key** followed by a payload:

- **key** = varint of `(field_number << 3) | wire_type`.
- Wire types: `0` = VARINT (int32, int64, uint32, uint64, sint32, sint64, bool, enum); `1` = I64 (fixed64, sfixed64, double: 8 bytes little-endian); `2` = LEN (string, bytes, embedded messages, packed repeated fields: a varint length, then that many bytes); `5` = I32 (fixed32, sfixed32, float). (Types 3 and 4 are deprecated groups.)
- Fields can appear in any order; a field number can repeat (that is how `repeated` non-packed fields are encoded).

**Varint (base-128).** Split the number into 7-bit groups, least significant group first; set the high bit (0x80) of every byte except the last. So 1–127 take 1 byte, up to 16,383 take 2 bytes, and so on.

```text
300 = 0b1_0010_1100
low 7 bits   = 010_1100 = 0x2C  → more follows → 0x2C | 0x80 = 0xAC
next 7 bits  = 000_0010 = 0x02  → last byte    → 0x02
300 → AC 02
decode: (0xAC & 0x7F) + (0x02 << 7) = 44 + 256 = 300
```

**Negative numbers and zigzag.** A plain `int32`/`int64` stores a negative value as its 64-bit two's-complement, which is a huge unsigned number: −3 becomes the 10 bytes `FD FF FF FF FF FF FF FF FF 01`. The `sint32`/`sint64` types first apply **zigzag encoding**, mapping signed to unsigned so that small magnitudes stay small:

```text
zigzag(n) = (n << 1) XOR (n >> 63)     (arithmetic shift; for 32-bit: n >> 31)
 0 → 0,  −1 → 1,  1 → 2,  −2 → 3,  2 → 4,  …,  −3 → 5,  −64 → 127,  64 → 128
decode: (z >> 1) XOR −(z AND 1)
```

#### Worked example 3: encoding a Protobuf message byte by byte

Schema (proto3):

```proto
syntax = "proto3";
message Reading {
  string sensor = 1;
  int64  count  = 2;
  sint32 delta  = 3;
  repeated string tags = 4;
  bool   active = 5;
}
```

Value: `sensor = "t-7", count = 300, delta = -3, tags = ["roof", "north"], active = true`.

```text
field 1, LEN:    key (1<<3)|2 = 0x0A, length 03, "t-7" = 74 2D 37      → 0A 03 74 2D 37
field 2, VARINT: key (2<<3)|0 = 0x10, 300 = AC 02                      → 10 AC 02
field 3, VARINT: key (3<<3)|0 = 0x18, zigzag(−3) = 5                   → 18 05
field 4, LEN:    key (4<<3)|2 = 0x22, length 04, "roof"                → 22 04 72 6F 6F 66
field 4, LEN:    key 0x22, length 05, "north"                          → 22 05 6E 6F 72 74 68
field 5, VARINT: key (5<<3)|0 = 0x28, true = 1                         → 28 01
total = 5 + 3 + 2 + 6 + 7 + 2 = 25 bytes
```

A Python encoder and decoder that produce and parse exactly these bytes:

```python
def varint(n):
    """Unsigned LEB128: 7 bits per byte, low group first, MSB=1 means 'more'."""
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)

def zigzag(n):              # sint32/sint64: 0,-1,1,-2,2 -> 0,1,2,3,4
    return (n << 1) ^ (n >> 63)

def key(field, wire):       # wire 0 = varint, 2 = length-delimited
    return varint((field << 3) | wire)

def string_field(field, s):
    data = s.encode()
    return key(field, 2) + varint(len(data)) + data

msg = (string_field(1, "t-7")
       + key(2, 0) + varint(300)
       + key(3, 0) + varint(zigzag(-3))
       + string_field(4, "roof") + string_field(4, "north")
       + key(5, 0) + varint(1))
print(msg.hex(" "), len(msg))
print("int64 -3 as plain varint:", varint(-3 & (2**64 - 1)).hex(" "))

def decode(buf):
    i, fields = 0, []
    def read_varint():
        nonlocal i
        shift = result = 0
        while True:
            b = buf[i]; i += 1
            result |= (b & 0x7F) << shift
            shift += 7
            if not b & 0x80:
                return result
    while i < len(buf):
        k = read_varint()
        field, wire = k >> 3, k & 7
        if wire == 0:
            fields.append((field, read_varint()))
        elif wire == 2:
            n = read_varint(); fields.append((field, buf[i:i + n])); i += n
        else:
            raise ValueError("wire type not handled in this sketch")
    return fields
print(decode(msg))
```

Output:

```text
0a 03 74 2d 37 10 ac 02 18 05 22 04 72 6f 6f 66 22 05 6e 6f 72 74 68 28 01 25
int64 -3 as plain varint: fd ff ff ff ff ff ff ff ff 01
[(1, b't-7'), (2, 300), (3, 5), (4, b'roof'), (4, b'north'), (5, 1)]
```

These bytes were also checked against the official Python `protobuf` runtime with an equivalent message definition: it serialized the same 25 bytes. Notice the decoder can **skip a field it does not know** using only the wire type (a varint ends at a byte without the high bit; a LEN field says its own length). That is what gives Protobuf forward compatibility. Two details: the decoder returns 5 for field 3 (the reader's schema says `sint32`, so it un-zigzags to −3), and in proto3 a field equal to its default (0, empty string, false) is simply not written.

Thrift is very similar: its BinaryProtocol uses fixed-width integers, and its CompactProtocol packs field tag and type into one byte and uses variable-length integers, much like Protobuf.

#### Schema evolution rules for numbered fields

The **field number is the identity of a field**. Names exist only in the schema (and in JSON/text mappings).

| Change | Effect | Safe? |
|---|---|---|
| Add a field with a new number | old code skips the unknown number (forward compatible); new code reading old data sees the default value (backward compatible) | yes, if the new field is optional (in proto2, never add a `required` field) |
| Remove a field | new code ignores it in old data; old code reading new data sees it missing and uses its default | yes if it was not `required`; **reserve** the number (and name) so it is never reused with a different meaning |
| Rename a field | binary wire format unchanged | safe for binary encoding; breaks JSON mapping, text format and code that uses names |
| Change a field number | readers interpret it as a different field | **no** |
| `int32` ↔ `int64` ↔ `uint32` ↔ `uint64` ↔ `bool` | same varint wire type | wire-compatible, but values may be truncated (e.g. an old 32-bit reader receiving a 64-bit value) |
| `sint32` ↔ `int32` | zigzag vs plain varint interpretation | **no**: −3 encoded as sint32 (5) reads as int32 5 |
| `string` ↔ `bytes` | both LEN | ok if the bytes are valid UTF-8 |
| singular → `repeated` (string, bytes, message) | new reader of old data sees a list of 0 or 1 elements; old reader of new data typically keeps the last element | works, but loses data for old readers |

**Unknown-field preservation.** If old code decodes a record containing a field it does not know, modifies something, and re-encodes it, does the unknown field survive? Modern Protobuf runtimes keep unknown fields and write them back (the check above: an "old" two-field class parsed the 25-byte message and re-serialized all 25 bytes). Hand-written code that maps into its own objects often drops them, losing data written by newer code.

### Writer and reader schemas

**Apache Avro** (started in the Hadoop ecosystem) also uses a schema, written in JSON or in an IDL, but the encoded data contains **no field numbers and no field names**: just the values, concatenated in the order the schema lists the fields.

Avro primitive encodings:

- `int`, `long`: zigzag then varint (same zigzag as Protobuf's `sint64`). 300 → zigzag 600 → `D8 04`.
- `string`, `bytes`: length as a `long`, then the bytes.
- `boolean`: one byte; `null`: zero bytes; `float`/`double`: 4/8 bytes little-endian.
- `array`/`map`: one or more blocks, each a `long` count followed by that many items, ending with a count of 0.
- `union` (e.g. `["null", "string"]`): the branch index as a `long`, then the value. Optional fields are written as a union with `null`.
- `record`: the fields' encodings concatenated, in schema order.

Because there are no tags, you can only parse Avro data if you know **exactly the schema it was written with**. Avro therefore distinguishes:

- the **writer's schema**: the one the encoding application used;
- the **reader's schema**: the one the decoding application expects (generated into its code).

They need not be identical, only **compatible**. The Avro library **resolves** them, matching fields **by name**:

1. Decode the data using the writer's schema (the only way to know where each value starts).
2. A field in both schemas: take its value (field order may differ; types may be **promoted**: `int` → `long`, `float`, `double`; `long` → `float`, `double`; `float` → `double`; `string` ↔ `bytes`).
3. A field only in the writer's schema: **ignore** it.
4. A field only in the reader's schema: fill in the reader's **default value**; if it has no default, resolution fails.
5. Aliases in the reader's schema let it accept a renamed writer field.

#### Worked example 4: Avro bytes and schema resolution

```python
def zz_varint(n):                       # Avro int/long: zigzag, then varint
    n = (n << 1) ^ (n >> 63)
    out = bytearray()
    while n > 0x7F:
        out.append((n & 0x7F) | 0x80); n >>= 7
    out.append(n)
    return bytes(out)

def encode(schema, value):
    if isinstance(schema, list):                         # union: branch index + value
        branch = 0 if value is None else 1               # sketch: ["null", X] only
        return zz_varint(branch) + (b"" if value is None else encode(schema[1], value))
    t = schema if isinstance(schema, str) else schema["type"]
    if t == "null":   return b""
    if t == "long":   return zz_varint(value)
    if t == "string": d = value.encode(); return zz_varint(len(d)) + d
    if t == "array":
        body = b"".join(encode(schema["items"], v) for v in value)
        return (zz_varint(len(value)) + body if value else b"") + zz_varint(0)
    if t == "record":                                    # fields in schema order, no names/tags
        return b"".join(encode(f["type"], value[f["name"]]) for f in schema["fields"])
    raise ValueError(t)

class Reader:
    def __init__(self, buf): self.buf, self.i = buf, 0
    def long(self):
        shift = n = 0
        while True:
            b = self.buf[self.i]; self.i += 1
            n |= (b & 0x7F) << shift; shift += 7
            if not b & 0x80: break
        return (n >> 1) ^ -(n & 1)
    def read(self, schema):
        if isinstance(schema, list):
            return self.read(schema[self.long()])
        t = schema if isinstance(schema, str) else schema["type"]
        if t == "null":   return None
        if t == "long":   return self.long()
        if t == "string":
            n = self.long(); s = self.buf[self.i:self.i + n].decode(); self.i += n; return s
        if t == "array":
            items = []
            while (count := self.long()) != 0:
                items += [self.read(schema["items"]) for _ in range(count)]
            return items
        if t == "record":
            return {f["name"]: self.read(f["type"]) for f in schema["fields"]}
        raise ValueError(t)

def resolve(writer, reader, buf):
    """Decode with the WRITER schema, then project onto the READER schema by field name."""
    data = Reader(buf).read(writer)
    out = {}
    for f in reader["fields"]:
        if f["name"] in data:
            out[f["name"]] = data[f["name"]]
        elif "default" in f:
            out[f["name"]] = f["default"]
        else:
            raise ValueError(f"incompatible: reader field {f['name']} has no default")
    return out                                  # writer-only fields are ignored

writer = {"type": "record", "name": "Reading", "fields": [
    {"name": "sensor", "type": "string"},
    {"name": "count",  "type": "long"},
    {"name": "tags",   "type": {"type": "array", "items": "string"}},
    {"name": "note",   "type": ["null", "string"], "default": None}]}
reader = {"type": "record", "name": "Reading", "fields": [
    {"name": "tags",   "type": {"type": "array", "items": "string"}},
    {"name": "sensor", "type": "string"},
    {"name": "unit",   "type": "string", "default": "celsius"},
    {"name": "count",  "type": "long"}]}

rec = {"sensor": "t-7", "count": 300, "tags": ["roof", "north"], "note": None}
buf = encode(writer, rec)
print(buf.hex(" "), len(buf))
print(Reader(buf).read(writer))
print(resolve(writer, reader, buf))
print([zz_varint(n).hex() for n in (0, -1, 1, -2, 2, 63, -64, 64, 300)])
```

Output:

```text
06 74 2d 37 d8 04 04 08 72 6f 6f 66 0a 6e 6f 72 74 68 00 00 20
{'sensor': 't-7', 'count': 300, 'tags': ['roof', 'north'], 'note': None}
{'tags': ['roof', 'north'], 'sensor': 't-7', 'unit': 'celsius', 'count': 300}
['00', '01', '02', '03', '04', '7e', '7f', '8001', 'd804']
```

Reading the bytes: `06` = zigzag length 3, then `t-7`; `d8 04` = zigzag 600 = 300; `04` = array block of 2 items, `08 roof` (length 4), `0a north` (length 5), `00` = end of array; final `00` = union branch 0 (`null`, no further bytes). Total 4 + 2 + 1 + 5 + 6 + 1 + 1 = 20 bytes. The reader reorders fields, ignores `note` (writer only) and fills `unit` from its default. This toy resolves after decoding; the real library resolves the two schemas once and then decodes directly into the reader's shape, but the rules are the same.

#### Avro evolution rules

| Change | Backward (new reader, old data) | Forward (old reader, new data) |
|---|---|---|
| Add a field **with** a default | ok: default fills it | ok: old reader ignores it |
| Add a field without a default | **breaks**: nothing to fill it with | ok |
| Remove a field that had a default | ok: new reader ignores it | ok: old reader uses its default |
| Remove a field without a default | ok | **breaks** |
| Rename a field | ok only with an alias in the reader | **breaks** (old reader cannot match the new name) |
| Change type | ok only for allowed promotions | ok only if the old reader can promote the new type |

So, **to keep full (both-way) compatibility in Avro, only add or remove fields that have default values.** Avro has no implicit `null`: to allow a field to be missing you declare a union such as `["null", "long"]` with `"default": null`; the default must belong to the union's first branch.

#### How does the reader learn the writer's schema?

Including the full schema with every record would cost more than the data. Options depend on context:

- **Large file with many records** (Avro object container files, e.g. in Hadoop): write the schema once in the file header.
- **Database with individually written records**: store a schema version number with each record and keep a table of versions; the reader looks up the writer's schema by version.
- **Network connection**: negotiate the schema when the connection is set up (Avro RPC does this).
- **Message streams**: prefix each message with a schema ID registered in a **schema registry** (e.g. Confluent's wire format: a magic byte and a 4-byte schema ID, then the Avro or Protobuf payload).

Avro's tag-free design suits **dynamically generated schemas**: for example, dumping a relational database, you can generate an Avro schema from the table definitions and regenerate it whenever columns change; fields match by column name, so nobody has to assign field numbers by hand. Avro also works without code generation in dynamic languages, since the file header carries the schema.

### Schema benefits

Schema-based binary formats (Protobuf, Thrift, Avro) have several advantages over schemaless JSON:

- **Compact**: field names are not repeated in every record.
- **Documentation that cannot drift**: the schema is required for decoding, so it is always up to date.
- **Compatibility can be checked mechanically before deployment**: a **schema registry** stores every version of each schema and rejects a new version that violates the configured compatibility mode, typically:
  - `BACKWARD`: new schema can read data written with the previous one (upgrade consumers first);
  - `FORWARD`: data written with the new schema can be read with the previous one (upgrade producers first);
  - `FULL`: both; `*_TRANSITIVE` variants check against all earlier versions, not only the latest; `NONE`: no check.
- **Code generation** gives type checking in statically typed languages.

Limits: an IDL describes types, not meaning. A field `temperature: double` does not say Celsius or Fahrenheit; a valid range, units, currency, time zone and business rules need extra constraints, validation code or documentation. Changing the *meaning* of a field while keeping its type is invisible to the compatibility checker and breaks consumers.

## Dataflow patterns

Choose the compatibility rule from who retains and consumes each version.

Encoded data flows from one process to another in three main ways: through **databases**, through **service calls** (REST/RPC, and workflows built on them), and through **asynchronous messages**. Each implies different producers, consumers and lifetimes, hence different compatibility needs.

### Databases

A process writing to a database encodes data; a process reading decodes it. The reader may be a later version of the same program ("sending a message to your future self"), so **backward compatibility** is clearly needed. During a rolling upgrade, an *old* instance may also read a row written by a *new* instance, so **forward compatibility** is needed too.

Key phrase: **data outlives code**. Deploying new code takes minutes; a row written five years ago keeps its old encoding unless something rewrites it. Rewriting (migrating) a large table is expensive, so most relational databases support cheap schema changes such as adding a nullable column with no default: old rows are not rewritten; the database fills in `NULL` when reading them.

**The lost-field hazard.** New code adds a field and writes rows containing it. Old code (still running) reads such a row into its own model object, which has no slot for the new field, updates another field, and writes the row back. The new field is silently erased. Defences: formats/libraries that preserve unknown fields, upgrading all readers before writers start using the field, or partial updates (`UPDATE ... SET a = ?`) instead of read-modify-write of whole records.

Safe migration order for adding a required field (an "expand and contract" sequence):

1. Add the column/field as optional (nullable or with a default). Deploy code that can read both shapes.
2. Deploy code that writes the new field.
3. Backfill old rows.
4. Only then tighten the invariant (NOT NULL, required) and remove code paths for the old shape.

**Archival storage.** Snapshots for backups or a data warehouse are written in one go, so they can be encoded consistently with the latest schema, often as Avro object container files or a column-oriented format such as Parquet (see [chapter 4](04-storage.md)).

### APIs and RPC

The common arrangement: **clients** make requests to **servers** that expose an API over the network. Browsers and mobile apps call web servers; servers call other services (a service-oriented or **microservices** architecture), where each service is owned by one team, deployed independently, and has its own database that other services do not access directly.

Compatibility for services: you can usually assume **servers are upgraded first and clients later**. Then:

- **requests** need **backward compatibility** (a new server must accept requests from old clients);
- **responses** need **forward compatibility** (an old client must tolerate responses from a new server, e.g. ignore new fields).

When a breaking change is unavoidable, services keep several API versions side by side (version in the URL, in an `Accept` header, or tied to the client's API key).

#### REST and RPC styles

- **REST** is a design philosophy built on HTTP: resources identified by URLs, standard methods (GET, PUT, POST, DELETE), HTTP features for caching, authentication and content negotiation. APIs are often described with **OpenAPI** (Swagger) definitions, from which documentation and client code can be generated. JSON is the usual encoding.
- **RPC (remote procedure call)** frameworks make a network request look like calling a function: gRPC (Protobuf over HTTP/2), Thrift, Avro RPC, and others. Modern ones are explicit about remoteness: futures/promises for async calls, streaming, deadlines, service discovery.

#### The problems with RPC

The RPC idea of **location transparency** ("a remote call is just like a local call") is flawed, because a network call is fundamentally different:

1. **Unpredictable failure.** A local call succeeds or throws. A network request can be lost, the response can be lost, or the remote machine can be slow or unavailable, for reasons outside your control.
2. **Timeouts leave you not knowing.** If no response arrives, you cannot tell whether the request never arrived, was processed and the response was lost, or is still being processed.
3. **Retries can duplicate effects.** Retrying a request whose response was lost performs the action twice (two charges, two emails) unless the operation is **idempotent** (performing it twice has the same effect as once) or deduplicated.
4. **Latency is variable and much larger**: microseconds locally, milliseconds to seconds remotely, depending on network and server load.
5. **No pointers or shared memory**: all parameters must be encoded into bytes; large objects are costly; objects referencing other objects cannot be passed by reference.
6. **Type systems differ across languages**: the RPC framework must translate types (e.g. JavaScript's number limit above 2⁵³), which is lossy.

So treat remote calls as **messages that may fail, be delayed, or be duplicated**: set deadlines, retry with exponential backoff and jitter, bound the number of retries, and make side-effecting operations idempotent.

**Load balancing and discovery.** A client must find a server: hardware or software load balancers, DNS, service discovery systems (a registry of healthy instances), and **service meshes** (sidecar proxies that handle routing, retries, encryption and metrics) are the usual mechanisms.

#### Worked example 5: an idempotency key makes a retry safe

The client generates a unique key for each logical operation (not for each attempt) and sends it with every retry. The server records the key in the **same transaction** as the effect.

```python
import sqlite3
db = sqlite3.connect(":memory:")
db.execute("CREATE TABLE payments (idem_key TEXT PRIMARY KEY, account TEXT, cents INTEGER)")
db.execute("CREATE TABLE balances (account TEXT PRIMARY KEY, cents INTEGER)")
db.execute("INSERT INTO balances VALUES ('alice', 10000)")

def charge(idem_key, account, cents):
    with db:                                    # one transaction: dedupe + effect together
        cur = db.execute("INSERT OR IGNORE INTO payments VALUES (?, ?, ?)",
                         (idem_key, account, cents))
        if cur.rowcount == 0:
            return "duplicate: already applied"
        db.execute("UPDATE balances SET cents = cents - ? WHERE account = ?", (cents, account))
        return "applied"

print(charge("req-81f3", "alice", 2500))
print(charge("req-81f3", "alice", 2500))         # client retry after a timeout
print(db.execute("SELECT cents FROM balances").fetchone()[0])
```

Output:

```text
applied
duplicate: already applied
7500
```

10000 − 2500 = 7500: one charge despite two requests. If the key were recorded in a separate step after the charge, a crash between the two would let a retry charge again. A production version also stores the original response so the retry gets the same answer, and expires old keys after a retention window.

### Durable workflows

A business process often spans several services: charge a card, reserve stock, ship, send an email. If the orchestrating process crashes halfway, what happens? **Workflow engines** and **durable execution** frameworks (Temporal, Restate, AWS Step Functions, Cadence and others; older workflow systems used BPMN) address this:

- A **workflow** is a sequence of steps; each step that interacts with the outside world is an **activity** (or task).
- The engine **records each activity's result in a durable log** before moving on.
- If the process running the workflow fails, another worker **re-executes the workflow function from the beginning**, but for every activity that already completed, the engine returns the recorded result instead of calling it again. The workflow resumes where it left off.

Requirements this imposes:

- The workflow code must be **deterministic**: given the same recorded results it must make the same sequence of calls (no direct use of random numbers, the clock or unrecorded I/O; the frameworks provide deterministic substitutes).
- Changing the workflow code while executions are in flight needs **versioning**, because replay of an old execution against new code may take a different path.
- **Exactly-once execution of external effects is not guaranteed**: if a worker crashes after the activity's effect happened but before its result was recorded, the activity runs again. External calls must therefore be idempotent (e.g. pass an idempotency key derived from the workflow ID and step).

#### Worked example 6: replay from a journal

```python
journal = []          # durable history of completed steps (would live in a database)
side_effects = []     # what the outside world actually saw

class Crash(Exception): pass

def run_workflow(order, crash_after=None):
    step = 0
    def activity(name, fn):
        nonlocal step
        if step < len(journal):                 # replay: reuse the recorded result
            assert journal[step][0] == name, "workflow code is not deterministic"
            result = journal[step][1]
        else:                                   # first execution: do it, then record
            result = fn()
            journal.append((name, result))
        step += 1
        if crash_after == step:
            raise Crash(f"crashed after step {step}")
        return result

    pay_id = activity("charge", lambda: side_effects.append(f"charge {order}") or "pay-1")
    ship_id = activity("ship", lambda: side_effects.append(f"ship {order}") or "ship-9")
    activity("email", lambda: side_effects.append(f"email {order}") or "ok")
    return pay_id, ship_id

try:
    run_workflow("A17", crash_after=1)
except Crash as e:
    print(e)
print(run_workflow("A17"))                      # the engine re-runs the function
print(side_effects)
print(journal)
```

Output:

```text
crashed after step 1
('pay-1', 'ship-9')
['charge A17', 'ship A17', 'email A17']
[('charge', 'pay-1'), ('ship', 'ship-9'), ('email', 'ok')]
```

The second run replays `charge` from the journal (no second charge appears in `side_effects`) and executes `ship` and `email` for the first time. Notice the gap the toy also has: between `fn()` and `journal.append(...)` a crash would re-run the charge on replay, which is exactly why the charge itself needs an idempotency key.

### Event-driven boundaries

**Asynchronous message passing** sits between RPC and databases: a producer sends a message to an intermediary, a **message broker** (message queue), which stores it temporarily and delivers it to consumers. Compared with direct RPC, a broker:

- acts as a **buffer** if the consumer is slow or unavailable, improving reliability;
- **redelivers** messages to a consumer that crashed, so messages are not lost;
- **decouples** sender and recipient: the sender need not know the recipient's address (useful when consumers are added, scaled or moved);
- allows **one message to reach several consumers** (fan-out/publish-subscribe);
- is usually **one-way**: the sender does not wait for a response (a reply, if any, is a separate message on another channel).

Broker styles: traditional queues (RabbitMQ, ActiveMQ, cloud queue services) delete a message once a consumer acknowledges it; **log-based** brokers (Kafka, Kinesis, Pulsar) keep an ordered, retained log that consumers read by offset and can replay (see [chapter 12](12-streams.md)). Typically a producer publishes to a named **topic** (or queue), and the broker delivers to consumers or consumer groups subscribed to it. **Event-driven architecture** builds systems from services that publish facts ("order placed") and react to others' events, rather than calling each other directly. Related: **distributed actor frameworks** (Erlang/OTP, Akka, Orleans) send messages between actors that may live on different nodes, with the same compatibility issues during rolling upgrades.

Compatibility for messages:

- Producers and consumers are deployed independently, so both directions are needed during upgrades.
- In a retained log, an event written today may be **replayed years later** by a consumer built against a newer schema (backward compatibility), and a consumer not yet upgraded may receive events from a newer producer (forward compatibility). A schema registry with a `FULL_TRANSITIVE`-style mode is a common way to enforce this.
- A consumer that republishes a message to another topic must **preserve unknown fields** or it erases data from newer producers.
- Brokers usually guarantee **at-least-once** delivery: consumers must tolerate **duplicates** (idempotent processing, dedupe by event ID) and possibly reordering across partitions.
- Messages may be just bytes to the broker; the meaning, versioning and ownership of the event schema are the producers' and consumers' responsibility.

## Common mistakes / exam traps

- **Swapping backward and forward compatibility.** Backward: new code reads old data. Forward: old code reads new data. Name the reader and the writer before answering.
- **"Requests need forward compatibility."** If servers upgrade first, requests (from old clients to new servers) need backward compatibility and responses need forward compatibility.
- **Reusing a deleted Protobuf field number.** Old data with the old meaning will be misread. Mark it `reserved`.
- **Changing `int32` to `sint32`** (or back): same wire type, different interpretation; values change silently.
- **Using `int32` for values that are often negative.** Each negative value costs 10 bytes; use `sint32`/`sint64`.
- **Forgetting the field-number cost.** Keys for field numbers 1–15 fit in one byte; 16–2047 take two (key for field 16 = `80 01`). Put frequent fields at 1–15.
- **Thinking Avro data can be read without the writer's schema.** It cannot: there are no tags or lengths per field to guide parsing.
- **Adding an Avro field without a default** breaks backward compatibility; removing a field without a default breaks forward compatibility.
- **Expecting a schema check to catch semantic changes** (units, meaning, valid range). It only checks structure.
- **Trusting JSON numbers above 2⁵³** to survive every parser. Send big IDs as strings.
- **Decoding pickle/Java serialization from untrusted input.** Deserialization can execute code.
- **Treating a timeout as a failure.** It means "unknown outcome"; blind retries duplicate non-idempotent effects.
- **Believing durable execution gives exactly-once side effects.** It gives replay of the workflow logic; external calls still need idempotency.
- **Old code rewriting a record it does not fully understand** and erasing new fields.

## Takeaway

Match compatibility to replay and rolling deployment; test version pairs and bound input parsing.

### Cheat sheet

```text
Encoding = in-memory objects → bytes ; decoding = bytes → objects
Backward compatible  = new code reads old data      Forward compatible = old code reads new data
Native serialization (pickle, Java Serializable): language lock-in, RCE risk, weak versioning, slow
JSON pitfalls: no int/float distinction, doubles exact only to 2^53 = 9,007,199,254,740,992,
               no binary (Base64 = +33 %), optional schemas; CSV: no schema, quoting chaos
Protobuf key   = varint((field_number << 3) | wire_type)   wire types 0 VARINT, 1 I64, 2 LEN, 5 I32
Varint         7 bits per byte, low group first, 0x80 = more; 300 → AC 02; 150 → 96 01
Zigzag         (n << 1) XOR (n >> 63): 0→0, −1→1, 1→2, −2→3, −3→5; sint32/sint64 and Avro int/long
Protobuf rules add with new number ✓ ; delete → reserve number ; never change numbers ;
               rename OK on binary wire ; int32↔int64 truncation risk ; int32↔sint32 ✗
Avro           no tags; values in schema order; must know writer schema; resolve by NAME:
               writer-only → ignore, reader-only → default (else error), promotions int→long→float→double
               full compatibility ⇔ only add/remove fields WITH defaults; optional = union ["null", T]
Writer schema  file header | version number per DB record | connection negotiation | registry ID per message
Registry modes BACKWARD (upgrade consumers first), FORWARD (producers first), FULL, *_TRANSITIVE, NONE
Databases      data outlives code; both directions needed; beware old code dropping new fields;
               expand → migrate/backfill → contract
Services       servers first: requests backward-compatible, responses forward-compatible; API versions
RPC problems   lost requests/responses, timeouts = unknown outcome, retries duplicate, variable latency,
               no pointers, cross-language types → deadlines, backoff+jitter, idempotency keys
Durable exec.  journal activity results; replay deterministic workflow code; activities still need idempotency
Brokers        buffer, redelivery, decoupling, fan-out, one-way; at-least-once → dedupe; preserve unknown fields
```

## Check yourself

**1.** Can a renamed field be safe in all formats?

**Solution.** No. Semantics depend on names, numeric tags, compatibility configuration, and migration order. In Protobuf or Thrift binary encoding a rename is invisible on the wire (only the field number is sent), but the JSON mapping, text format and any code using the name break. In Avro, fields are matched by name, so a rename breaks resolution unless the reader declares an alias (which gives backward compatibility only: old readers still do not know the new name). In plain JSON, the name *is* the key, so every reader that looks for the old key breaks.

**2.** Decode the Protobuf bytes `38 96 01 62 02 68 69`.

**Solution.** `38` = 0b0011_1000 = 56: field number 56 >> 3 = 7, wire type 56 & 7 = 0 (varint). `96 01`: 0x96 has the continuation bit; value = (0x96 & 0x7F) + (0x01 << 7) = 22 + 128 = 150. `62` = 98: field 98 >> 3 = 12, wire type 98 & 7 = 2 (LEN). `02`: length 2; `68 69` = "hi". So field 7 = 150 and field 12 = "hi" (7 bytes in total).

**3.** Encode as varints: (a) 1,000,000 as `uint64`; (b) −129 as `sint64`; (c) the key of field 16 with wire type 0. 

**Solution.** (a) 1,000,000 = 0xF4240. Low 7 bits: 1,000,000 mod 128 = 64 = 0x40 → `C0` (with continuation); 1,000,000 >> 7 = 7812; 7812 mod 128 = 4 → `84`; 7812 >> 7 = 61 = 0x3D, last → `C0 84 3D`. Check: 64 + 4·128 + 61·16384 = 64 + 512 + 999,424 = 1,000,000 ✓. (b) zigzag(−129) = 2·129 − 1 = 257 = 0b1_0000_0001 → low 7 bits 1 → `81`, then 2 → `02`: `81 02`. (c) (16 << 3) | 0 = 128 → `80 01`, two bytes: field numbers above 15 cost an extra key byte.

**4.** An Avro writer schema has fields `id: long`, `email: string`, `age: int`. A reader schema has `id: long`, `age: long`, `country: string` with default `"unknown"`. What does the reader produce for a record (id 5, email "a@b.example", age 41)? Is the change from writer to reader backward compatible? Forward compatible?

**Solution.** Matching by name: `id` = 5; `age` 41 is promoted from int to long; `email` is ignored (writer only); `country` = "unknown" (reader default). Result: {id: 5, age: 41, country: "unknown"}. Backward (new reader, old data): yes, as just shown. Forward (old reader = the writer schema, reading data written with the new schema): the old reader needs `email`, which the new data lacks, and `email` has no default in the old schema → fails. Also the old reader's `age: int` cannot read a `long` (no demotion). So not forward compatible; to fix, give `email` a default in the old schema before removing it, and keep `age` as `int` or upgrade readers first.

**5.** Your team uses a log-based broker retained for 30 days and a schema registry. Consumers are upgraded on Mondays, producers on Thursdays. Which compatibility mode should the registry enforce, and why might the transitive variant matter?

**Solution.** Consumers move to a new schema before producers start writing with it, so new consumers must read data written with the old schema: `BACKWARD`. But the log is retained, so a consumer may also replay events up to 30 days old, written with several earlier schema versions; checking only against the latest version does not guarantee it can read all of them. `BACKWARD_TRANSITIVE` checks the new schema against every earlier version. If some consumers lag behind producers (not upgraded yet), forward compatibility is also needed, i.e. `FULL_TRANSITIVE`.

**6.** A REST API returns `{"tweet_id": 1500000000000000001}`. A JavaScript client stores the ID and later requests that tweet. What goes wrong, and what is the standard fix?

**Solution.** 1.5 × 10¹⁸ is far above 2⁵³ ≈ 9.007 × 10¹⁵. A JavaScript parser converts it to a double; doubles near 1.5 × 10¹⁸ are spaced 256 apart (2⁶⁰ ≤ x < 2⁶¹ gives a spacing of 2⁶⁰⁻⁵² = 2⁸), so the stored value is rounded to a nearby multiple of 256 and the client requests the wrong tweet (or a missing one). Fix: include the ID as a string as well (`"tweet_id_str": "1500000000000000001"`), and have clients use the string, or use a format with 64-bit integers.

**7.** An order service calls a payment service over gRPC with a 2-second deadline. The call times out. List the possible states of the payment and design a safe retry.

**Solution.** Possible states: the request never arrived (no charge); it arrived and is still being processed (charge pending); it was processed and the response was lost or late (charged). The caller cannot distinguish them. Safe design: the order service generates one idempotency key per payment (e.g. from the order ID) and sends it on every attempt; the payment service stores the key in the same transaction as the charge and, on a repeated key, returns the stored result without charging again. Retry with exponential backoff plus jitter, a bounded number of attempts, and an overall deadline; if still unknown, query payment status by key rather than charging blind.

**8.** Version 2 of an app adds a `nickname` field to user records stored as JSON documents. During the rollout, version 1 instances handle "update email" requests by loading the document into a `User` class (without `nickname`), changing `email`, and saving the whole document. What happens and how do you prevent it?

**Solution.** A user who set a nickname through a v2 instance can have it erased when a v1 instance rewrites the document from its `User` object, which has no place for the field: a forward-compatibility failure in the read-modify-write path. Prevention: make v1 preserve unknown fields (keep the raw document and merge changes into it), use partial updates (`$set: {email: ...}` / `UPDATE ... SET email = ?`), or roll out a v1.1 that preserves `nickname` everywhere before any v2 instance starts writing it.

**9.** A service embeds 3,000,000-byte images in JSON responses. Estimate the encoded size and suggest an alternative.

**Solution.** Base64 maps every 3 bytes to 4 characters: 3,000,000 / 3 × 4 = 4,000,000 bytes, a 33% increase (plus escaping and the cost of parsing a huge string). Alternatives: send the image as raw bytes in a separate HTTP response (or object storage URL) and keep only metadata in JSON, or use a binary format with a `bytes` type (Protobuf, Avro).

**10.** A durable workflow runs `reserve_stock → charge_card → send_email`. The worker crashes right after the payment provider accepted the charge but before the engine recorded the activity's result. What happens on recovery, and what must the activity do?

**Solution.** On recovery, the engine replays the workflow: `reserve_stock` returns its recorded result, but `charge_card` has no recorded result, so it is executed again and the provider would charge a second time. Durable execution guarantees the workflow logic resumes, not that external effects happen exactly once. The activity must be idempotent: pass a deterministic idempotency key (workflow ID + step name) to the payment provider, which deduplicates the second request and returns the original charge.

## Paired lab

Decode a tagged record while skipping a future field. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/05-encoding.py)
- [Rust source](../examples/rust/05-encoding.rs)
