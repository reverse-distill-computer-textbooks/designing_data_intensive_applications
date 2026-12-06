# Paired labs

Run from the repository root with Python 3.10+ and Rust 1.73+ (stable, edition 2021). No third-party libraries, databases, network traffic, sleep-based races, or data downloads are needed. These are small original teaching models with executable checks, not equivalents of the production systems under discussion.

```sh
python3 examples/python/06-replication.py
rustc --edition=2021 examples/rust/06-replication.rs -o /tmp/ddia-replication
/tmp/ddia-replication
sh examples/check.sh
```

Study the failure assertions first. Then vary one assumption: omit a tombstone, overwrite a stale version, let the watermark run ahead, or change one replica vector. Explain whether the result violates safety, trades completeness for timeliness, or simply changes performance. Chapter 14 uses synthetic boolean outcomes, never personal data.
