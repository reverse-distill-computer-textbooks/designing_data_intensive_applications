# Designing Data-Intensive Applications: Study Notes

Independent learning companion to [Designing Data-Intensive Applications](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/) by Martin Kleppmann and Chris Riccomini. Follows the 14-chapter second edition published in February 2026, not the 12-chapter 2017 edition.

The Pages reader has not been published. Read the Markdown chapters below, or run the same site locally.

## How to study

Read the chapter for the idea, then run the same lab in Python and Rust. Predict the result first. Change one assumption (such as the workload or failure schedule) and explain what changed. The labs are deliberately small teaching models, not production implementations.

- [Runnable examples and prerequisites](examples/README.md)
- Chapter index below. The browser reader uses the same `chapters.json` for its sidebar, section navigation, and search.

To run the reader on your computer, clone the repo and run:

```sh
python3 -m http.server 8000
```

Open [localhost:8000](http://localhost:8000/). If the browser cannot load the syntax-highlighting or Markdown libraries, the Markdown chapters are still available directly in the repository.

## Chapters

- [1. Trade-Offs in Data Systems Architecture](chapters/01-architecture.md)
- [2. Defining Nonfunctional Requirements](chapters/02-requirements.md)
- [3. Data Models and Query Languages](chapters/03-models.md)
- [4. Storage and Retrieval](chapters/04-storage.md)
- [5. Encoding and Evolution](chapters/05-encoding.md)
- [6. Replication](chapters/06-replication.md)
- [7. Sharding](chapters/07-sharding.md)
- [8. Transactions](chapters/08-transactions.md)
- [9. The Trouble with Distributed Systems](chapters/09-failures.md)
- [10. Consistency and Consensus](chapters/10-consensus.md)
- [11. Batch Processing](chapters/11-batch.md)
- [12. Stream Processing](chapters/12-streams.md)
- [13. A Philosophy of Streaming Systems](chapters/13-dataflow.md)
- [14. Doing the Right Thing](chapters/14-responsibility.md)

## Attribution

The notes, exercises, and code here are original study material. They are not the textbook or the publisher's code, figures, or exercises. The book title and authors identify the reference. The [MIT license](LICENSE) applies only to original material in this repository.
