# 14. Doing the Right Thing

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch14.html) by Martin Kleppmann and Chris Riccomini.

## Predictive analytics and consequences
A prediction changes the world when used to make decisions. Accuracy, purpose, recourse, and error distribution should all appear in an evaluation.
### Bias and unequal impact

Two groups can have identical accuracy but very different false-positive rates. Inspect error denominators and subgroup sample sizes; no single fairness statistic settles a policy choice.
### Responsibility

Assign responsibility for what to do when a model makes a mistake. Decision logs and appeal paths matter when decisions affect individuals.
### Feedback

A policy changes who receives attention and thus which observations appear in the training data. Measure outcomes independently where possible.

## Privacy and tracking

Start with the minimum necessary data and an explicit expiry or retention policy.
### Surveillance by accumulation

Each record may look harmless alone; combining several sources can reveal sensitive patterns. Assess linkage and access across derived stores.
### Consent and meaningful choice

Consent is not meaningful if the service is unusable without agreeing to unrelated tracking. Make deletion and opt-out paths as reachable as enrollment.
### Purpose limitations

Information collected for receipts should not automatically become training data. Track purpose, permitted readers, and handling along derived paths.
### Data and institutional power

Information asymmetry changes who can contest an outcome or bargain effectively. Provide transparency and procedures rather than relying on an unpublished internal process.
### Historical comparisons

New infrastructure may create broad social gains and concentrate harms. Review who benefits, who pays for mistakes, and whose outcomes are absent from the metrics.
### Regulation and self-governance

Laws and organizational guardrails are separate from engineering controls; implement and audit retention, access, review, and appeal within actual system boundaries.

## Takeaway

Measure who bears mistakes, limit data use, and design for accountability and recourse.

## Check yourself

Two groups each have 90% accuracy. Can you infer their false-positive rates match? Answer: no; accuracy mixes classes and can hide unequal error costs.

## Paired lab

Measure group error rates on equally accurate but unequal predictions. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/14-responsibility.py)
- [Rust source](../examples/rust/14-responsibility.rs)
