# 14. Doing the Right Thing

Independent study notes for the [second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch14.html) by Martin Kleppmann and Chris Riccomini.

## Learning goals

After this chapter you should be able to:

- Explain how predictive analytics turns data into decisions about people, and why errors, bias and missing recourse are engineering concerns, not just policy ones.
- Compute confusion-matrix metrics (accuracy, TPR, FPR, PPV) per group, show with numbers how base rates make fairness criteria conflict, and recognize the base-rate fallacy.
- Identify feedback loops and explain how they make a biased system look confirmed by its own data.
- Explain how tracking becomes surveillance through accumulation and linkage, why consent is often not meaningful, and how data concentrates power.
- Apply data minimization, purpose limitation and retention limits, and summarize what legislation such as the GDPR requires of a data system.

Earlier chapters asked whether systems are reliable, scalable and correct; this one asks what they do to the people whose data they hold. Engineers decide what to collect, how long to keep it, which features feed a model and whether there is an appeal path, so they share responsibility for outcomes.

## Predictive analytics and consequences
A prediction changes the world when used to make decisions. Accuracy, purpose, recourse, and error distribution should all appear in an evaluation.

**Predictive analytics** scores individuals from past data (credit risk, insurance premiums, fraud, applicant ranking, content selection, re-offending risk). Once a score drives a decision, a modelling error becomes a declined loan, a blocked account or a missed interview. Algorithmic decisions differ from human ones in:

- **Scale and uniformity.** One officer's quirks affect their customers; one model's systematic error hits everyone sharing a feature, and every service buying the same score may reject the same person.
- **Opacity.** People often cannot see the inputs, the logic, or even that a decision was automated, so they cannot correct or contest it.
- **Inevitable, uneven errors.** Every classifier has false positives and negatives; what matters is *who* bears them and at what cost.

So evaluate more than accuracy: the decision the score drives, error rates per group, the cost of each error type to the person, and the recourse available.

### Bias and unequal impact

Two groups can have identical accuracy but very different false-positive rates. Inspect error denominators and subgroup sample sizes; no single fairness statistic settles a policy choice.

Models learn from history, and history contains discrimination. Dropping a protected attribute (race, sex, religion) does not remove bias, because **proxies** (postcode, first name, purchase history) carry the same information, and the output then looks objective. Bias also comes from *unrepresentative samples* (face recognition trained mostly on light-skinned faces) and *biased labels* (with past arrests as labels, the model learns where police looked, not where crime happened).

**Confusion matrix vocabulary.** For a binary prediction (flagged / not flagged) against the true outcome:

```text
                  actually positive   actually negative
predicted pos          TP                  FP
predicted neg          FN                  TN

accuracy = (TP + TN) / n
TPR (recall, sensitivity) = TP / (TP + FN)      share of true positives caught
FPR = FP / (FP + TN)                            share of innocent people flagged
PPV (precision) = TP / (TP + FP)                share of flags that are correct
base rate p = (TP + FN) / n
```

Common fairness criteria compare these across groups:

- **Demographic parity**: equal flag rates, (TP + FP)/n.
- **Equalized odds**: equal TPR *and* equal FPR (errors fall equally on the innocent of each group).
- **Predictive parity / calibration**: equal PPV (a flag means the same thing in each group).

#### Worked example 1: same model quality, different base rates

Two groups of 1000 people. Group A has base rate 50 % (500 actual positives), group B 20 % (200). The model has the same TPR = 0.8 and FPR = 0.1 in both groups.

```python
def rates(n, base_rate, tpr, fpr):
    pos = round(n * base_rate); neg = n - pos
    tp = round(pos * tpr); fn = pos - tp
    fp = round(neg * fpr); tn = neg - fp
    return dict(TP=tp, FN=fn, FP=fp, TN=tn,
                accuracy=(tp + tn) / n, flagged=(tp + fp) / n,
                TPR=tp / pos, FPR=fp / neg, PPV=tp / (tp + fp))

for name, p in [("A", 0.5), ("B", 0.2)]:
    r = rates(1000, p, tpr=0.8, fpr=0.1)
    print(name, {k: round(v, 3) for k, v in r.items()})
```

Output:

```text
A {'TP': 400, 'FN': 100, 'FP': 50, 'TN': 450, 'accuracy': 0.85, 'flagged': 0.45, 'TPR': 0.8, 'FPR': 0.1, 'PPV': 0.889}
B {'TP': 160, 'FN': 40, 'FP': 80, 'TN': 720, 'accuracy': 0.88, 'flagged': 0.24, 'TPR': 0.8, 'FPR': 0.1, 'PPV': 0.667}
```

Check group B by hand: TP = 0.8 × 200 = 160, FN = 40, FP = 0.1 × 800 = 80, TN = 720; accuracy = (160 + 720)/1000 = 0.88; PPV = 160/240 = 0.667. Equalized odds holds (TPR and FPR are equal). Yet demographic parity fails (45 % vs 24 % flagged) and predictive parity fails: a flag on a group-B person is wrong one time in three (80 of 240), against about one in nine (50 of 450) in group A. Group B even has the *higher* accuracy. Which disparity matters depends on what a flag does to someone.

**Why you cannot have everything.** From the definitions, PPV = TPR·p / (TPR·p + FPR·(1 − p)). Solving for FPR:

```text
FPR = p/(1 − p) · (1 − PPV)/PPV · TPR
```

So if two groups have different base rates p and you insist on equal PPV *and* equal TPR, their FPRs are forced to differ. With PPV = 0.8 and TPR = 0.8: group A (p = 0.5) needs FPR = 1 · 0.25 · 0.8 = 0.2; group B (p = 0.2) needs FPR = 0.25 · 0.25 · 0.8 = 0.05. Unless the base rates are equal or the classifier is perfect, calibration and equalized odds cannot both hold. This impossibility result (published independently by Chouldechova and by Kleinberg, Mullainathan and Raghavan in 2016) is why choosing a fairness metric is a value judgment about whose errors matter, and why "the model is fair because it is accurate" is never a complete argument.

**The base-rate fallacy.** A screening test with 99 % sensitivity and 95 % specificity sounds excellent. Applied where only 1 % of people are positive: PPV = 0.99·0.01 / (0.99·0.01 + 0.05·0.99) = 0.0099 / 0.0594 ≈ 0.167. Five out of six people flagged are innocent. Rare-event prediction (fraud, terrorism, rare diseases) always produces mostly false alarms unless specificity is extreme, so a flag should trigger review, not punishment.

### Responsibility

Assign responsibility for what to do when a model makes a mistake. Decision logs and appeal paths matter when decisions affect individuals.

Human decision-makers answer to managers, courts and professional bodies; with "the algorithm", responsibility diffuses across data supplier, model builder, operator and the organization relying on it. Engineering obligations:

- **Decision logs** of model version, inputs and score per decision, so it can be explained, audited and reproduced (Chapter 13's auditability).
- **Explanation and recourse**: disclose automation, give the main reasons, allow correction of inputs and human review, as easy to reach as the decision itself.
- **Per-group monitoring in production**, since populations drift.
- **Named ownership** of each model's outcomes, including the decision to switch it off.
- **Data quality**: a stale address or a wrongly merged identity can harm someone who never learns why.

### Feedback

A policy changes who receives attention and thus which observations appear in the training data. Measure outcomes independently where possible.

A **feedback loop** arises when a system's predictions influence the data it is later trained or evaluated on. Examples: a credit score that lowers a person's credit limit, making late payments more likely, which lowers the score further; predictive policing that sends patrols where past arrests were recorded, which produces more recorded arrests there; recommendation systems that show more of what was clicked, narrowing what can be clicked (filter bubbles).

#### Worked example 2: a self-confirming allocation

Two districts have the same true incident rate (10 per day). Incidents are only recorded where officers patrol, and each day's 20 patrols are allocated from recorded history, which starts slightly uneven (11 vs 9).

```python
TRUE_RATE, PATROLS = 10, 20

def simulate(policy, days=5, start=(11, 9)):
    recorded = list(start)
    for _ in range(days):
        if policy == "proportional":
            share0 = recorded[0] / sum(recorded)
        else:                                    # "hotspot": all patrols to the top district
            share0 = 1.0 if recorded[0] >= recorded[1] else 0.0
        patrol = [PATROLS * share0, PATROLS * (1 - share0)]
        seen = [TRUE_RATE * p / PATROLS for p in patrol]   # detection follows presence
        recorded = [recorded[i] + seen[i] for i in range(2)]
    return [round(r, 1) for r in recorded], round(recorded[0] / sum(recorded), 3)

for pol in ("proportional", "hotspot"):
    print(pol, simulate(pol))
```

Output:

```text
proportional ([38.5, 31.5], 0.55)
hotspot ([61.0, 9.0], 0.871)
```

Proportionally, district 0 gets 55 % of patrols and so 55 % of new records daily: its share stays at 11/20 = 0.55 forever, never corrected although true rates are equal. Under "hotspot", district 0 records all 50 new incidents (5 days × 10), reaching 61/70 ≈ 0.871, and the data seems to *confirm* the policy. Remedies: measure outcomes independently of the system's decisions (victimization surveys, not arrests), randomize some decisions to keep exploring, and model the observation process.

## Privacy and tracking

Start with the minimum necessary data and an explicit expiry or retention policy.

Some collection serves the user (a recorded order fulfils a request). **Tracking** records behaviour for others' purposes (advertising, profiling); in ad-funded services the advertisers are the customers and users' attention and behaviour are the product.

### Surveillance by accumulation

Each record may look harmless alone; combining several sources can reveal sensitive patterns. Assess linkage and access across derived stores.

Location traces, purchases, browsing logs and sensor data from phones, cars and speakers together reveal health, religion, sexuality, relationships and politics, though no single record states them. Two mechanisms:

- **Inference**: patterns reveal facts nobody disclosed (a shopping basket that predicts pregnancy; app usage that predicts depression).
- **Linkage**: "anonymized" datasets can be joined on quasi-identifiers. Removing names is not anonymization.

#### Worked example 3: quasi-identifiers re-identify

A postcode has 20,000 residents. How many are unique on (birth date, sex)? Assuming birth dates spread over 80 years, there are 365 × 80 × 2 = 58,400 possible combinations, more than residents. Under a uniform model the chance that nobody else shares a given person's combination is (1 − 1/58,400)^19,999 ≈ e^(−0.342) ≈ 0.71.

```python
import random
from collections import Counter
random.seed(7)
N = 20_000
people = [(random.randrange(365 * 80), random.randrange(2)) for _ in range(N)]
full = Counter(people)
year = Counter((d // 365, s) for d, s in people)
print("unique with full birth date:", round(sum(1 for p in people if full[p] == 1) / N, 3))
print("smallest group with birth year only:", min(year.values()), " mean:", N / (80 * 2))
```

Output: `unique with full birth date: 0.702` and `smallest group with birth year only: 94  mean: 125.0`, matching the model. So an "anonymous" dataset with these three fields, joined with a voter roll or social profile, re-identifies about 70 % of residents. Coarsening to birth year (160 cells) puts everyone in a group of at least 94 here: *generalization*, as in k-anonymity. Its limits: a group may share a sensitive value, and high-dimensional data such as location traces resists anonymization. Differential privacy (calibrated noise on aggregates) protects statistics, not published raw records.

### Consent and meaningful choice

Consent is not meaningful if the service is unusable without agreeing to unrelated tracking. Make deletion and opt-out paths as reachable as enrollment.

Clicking "I agree" is weak consent:

- Users cannot know what they agree to: policies are long and vague, and future derived uses do not exist yet.
- One person's data reveals others (uploaded address books, a relative's DNA test).
- **No real choice** when the service is a social or economic necessity; the provider sets terms unilaterally.
- **Dark patterns**: pre-ticked boxes, a bright "accept all" beside a buried "manage options", opt-out much harder than opt-in.

Design for consent per purpose, low-collection defaults, withdrawal as easy as sign-up, and a service that works without non-essential tracking.

### Purpose limitations

Information collected for receipts should not automatically become training data. Track purpose, permitted readers, and handling along derived paths.

**Data minimization**: collect only what a stated purpose needs, as coarsely as serves it, for as long as needed. **Purpose limitation**: no reuse for an incompatible purpose without a new legal basis. In dataflow systems (Chapters 11–13):

- Propagate purpose and retention metadata to every derived dataset, so a training pipeline can check its inputs are allowed.
- Prefer aggregates: a location fix every 5 minutes is 12 × 24 × 365 = 105,120 points per user per year (≈ 1.05 × 10¹¹ rows for a million users), while a daily city-level summary is 365.
- Enforce retention on *every* derived copy (caches, indexes, backups, warehouse tables, training sets); untraceable derived data cannot be reliably deleted.
- Plan erasure in immutable logs: crypto-shredding, compaction with tombstones, or personal data kept outside the log and referenced by ID (Chapter 12).

### Data and institutional power

Information asymmetry changes who can contest an outcome or bargain effectively. Provide transparency and procedures rather than relying on an unpublished internal process.

Personal data is an asset (sold by brokers, acquired with companies, targeted by attackers) and a liability (breaches, insider misuse, compelled government access, a future owner or regime with different values). The safest data is data never collected. Whoever holds detailed profiles can set prices, terms and visibility for people who cannot see that information. Counterweights: transparency reports, published decision criteria, working data-access requests, and procedures to contest outcomes.

### Historical comparisons

New infrastructure may create broad social gains and concentrate harms. Review who benefits, who pays for mistakes, and whose outcomes are absent from the metrics.

Industrialization brought great gains alongside pollution and dangerous labour, curbed only later by regulation and public pressure. Data collection has similar side costs (privacy loss, discrimination, manipulation, security risk) borne by people outside the decision. Ask of any data system: who benefits, who bears the errors, and who is missing from the metrics.

### Regulation and self-governance

Laws and organizational guardrails are separate from engineering controls; implement and audit retention, access, review, and appeal within actual system boundaries.

**The EU General Data Protection Regulation (GDPR)**, applicable since 25 May 2018, has the principles lawfulness, fairness and transparency; purpose limitation; data minimization; accuracy; storage limitation; integrity and confidentiality (security); and accountability (being able to demonstrate compliance). Processing personal data needs a lawful basis: consent, contract, legal obligation, vital interests, public task or legitimate interests. Consent must be freely given, specific, informed and unambiguous, and as easy to withdraw as to give. Individuals have rights of access, rectification, erasure ("right to be forgotten"), restriction, data portability and objection, plus protection against decisions based *solely* on automated processing that have legal or similarly significant effects. Maximum fines are €20 million or 4 % of worldwide annual turnover, whichever is higher. Other laws follow similar lines (for example the California Consumer Privacy Act; the EU AI Act regulates high-risk AI systems by risk category).

For a data system this means: find all of a person's data across derived stores (access, portability), delete or correct it everywhere by a deadline (erasure), document purpose and retention per dataset, and explain automated decisions: the properties of a dataflow architecture with lineage. Laws are a floor and lag technology; self-governance means engineers, who know best what their systems can do, treat users' data as they would want their own treated, even where no law requires it yet.

## Common mistakes and exam traps

- **Judging fairness by overall accuracy**: it hides unequal FPRs (in worked example 1 the *more* accurate group has the worse PPV).
- **"We removed the protected attribute"**: proxies carry it.
- **Expecting all fairness criteria at once**: with unequal base rates and imperfect models, equal PPV and equal TPR/FPR are incompatible.
- **Ignoring base rates**: rare-event detectors produce mostly false positives.
- **Trusting metrics a model's own decisions generated** (feedback loops).
- **Equating de-identification with anonymity**: linkage on quasi-identifiers re-identifies.
- **Treating "I agree" as meaningful** when refusal is impractical or purposes are bundled.
- **Forgetting derived copies** in retention and erasure.

## Takeaway

Measure who bears mistakes, limit data use, and design for accountability and recourse.

Cheat sheet:

| Topic | Key points |
|---|---|
| Algorithmic decisions | Scale, opacity, inevitable errors; report error by group, cost of errors, recourse |
| Metrics | TPR = TP/(TP+FN); FPR = FP/(FP+TN); PPV = TP/(TP+FP); accuracy hides the split |
| Fairness criteria | Demographic parity, equalized odds (TPR & FPR), predictive parity (PPV): incompatible when base rates differ |
| Key identity | FPR = p/(1−p) · (1−PPV)/PPV · TPR |
| Base-rate fallacy | 99 % sensitive, 95 % specific, 1 % prevalence ⇒ PPV ≈ 16.7 % |
| Bias sources | Historical labels, proxies, unrepresentative samples |
| Accountability | Decision logs with model version and inputs, explanations, appeal to a human, owner per model |
| Feedback loops | Predictions shape future data; use independent outcome measures, randomized exploration |
| Surveillance | Inference + linkage; postcode + birth date + sex single out most people |
| Consent | Must be specific, informed, freely given, revocable; beware bundling and dark patterns |
| Minimization | Collect less, coarser, for a stated purpose; retention enforced on every derived copy; crypto-shredding |
| GDPR | Principles, six lawful bases, data-subject rights, automated-decision safeguards, fines up to €20 M or 4 % of turnover |

## Check yourself

Two groups each have 90% accuracy. Can you infer their false-positive rates match? Answer: no; accuracy mixes classes and can hide unequal error costs.

#### Practice problems

**1. Accuracy hides errors.** Group X: 100 people, 50 positive; the model gives TP = 45, FN = 5, FP = 5, TN = 45. Group Y: 100 people, 10 positive; TP = 2, FN = 8, FP = 2, TN = 88. Compute accuracy, TPR, FPR and PPV for each. Is the model "equally good" for both groups?

**Solution.** X: accuracy 90/100 = 0.90, TPR 45/50 = 0.90, FPR 5/50 = 0.10, PPV 45/50 = 0.90. Y: accuracy 90/100 = 0.90, TPR 2/10 = 0.20, FPR 2/90 ≈ 0.022, PPV 2/4 = 0.50. Same accuracy, but in Y 80 % of positives are missed and half the flags are wrong; if a flag means help (a medical referral), Y is badly under-served. Y's 10 positives also make its rates statistically fragile.

**2. Base-rate fallacy.** A fraud model has 98 % sensitivity and 99 % specificity; 0.1 % of transactions are fraudulent. What fraction of flagged transactions are fraud? What should the system do with a flag?

**Solution.** PPV = 0.98 × 0.001 / (0.98 × 0.001 + 0.01 × 0.999) = 0.00098 / 0.01097 ≈ 0.089. About 9 % of flags are fraud and 91 % are legitimate customers. A flag should trigger a low-cost check (step-up verification, manual review), not an automatic account closure, and the false-positive burden by customer group should be monitored.

**3. Forced trade-off.** Groups with base rates 0.3 and 0.1 are scored by models tuned to have TPR = 0.7 and PPV = 0.6 in both groups. What FPR must each group have? Verify with counts per 1000 people.

**Solution.** FPR = p/(1 − p) · (1 − PPV)/PPV · TPR. For p = 0.3: (0.3/0.7) · (0.4/0.6) · 0.7 = 0.200. For p = 0.1: (0.1/0.9) · (0.4/0.6) · 0.7 ≈ 0.052. Check for 1000 people with p = 0.3: TP = 0.7 × 300 = 210, FP = 0.2 × 700 = 140, PPV = 210/350 = 0.6 ✓. With p = 0.1: TP = 70, FP = 0.0519 × 900 ≈ 46.7, PPV = 70/116.7 = 0.6 ✓. Innocent members of the higher-base-rate group are flagged about 3.9 times as often (0.200/0.052): equal calibration forces unequal FPRs.

**4. Spot the loop.** A hiring model is trained on which past applicants were hired and rated highly. The company then interviews only applicants the model ranks highly. Explain the feedback loop and propose two mitigations.

**Solution.** Possibly biased past decisions become labels; the model reproduces them; only look-alikes of past hires are interviewed, so no data ever shows how others would have done, and the model's "accuracy" is measured on data its own choices generated. Mitigations: interview a random sample of lower-ranked applicants; audit selection rates and outcomes by group; use outcome measures less tied to past judgement; keep humans accountable with documented reasons.

**5. Re-identification.** A town postcode has 5,000 residents. Under the uniform model of worked example 3, what fraction are unique on (birth date, sex)? What is the average group size on (birth year, sex)? Which would you allow in a published dataset?

**Solution.** (1 − 1/58,400)^4,999 ≈ e^(−0.0856) ≈ 0.918, so about 92 % are unique: publishing full birth dates with postcode and sex is effectively publishing identities. On (birth year, sex) there are 160 cells, so the average group is 5,000/160 ≈ 31 (smaller cells exist at the age extremes). Even this should be combined with checks that no small cell is homogeneous in a sensitive attribute, or replaced by aggregate statistics with differential-privacy noise.

**6. Minimize a feature.** A ride-hailing app wants a "usual commute duration" feature for pricing. The current pipeline stores every rider's GPS fix every 5 seconds forever. Redesign the data collection and retention.

**Solution.** The purpose needs only trip start/end areas at coarse resolution (a 1 km cell or neighbourhood) and durations. Collect precise location only during active trips, for that trip's routing, safety and billing, and coarsen or delete it after a short window (say 30 days, or as dispute rules require). Keep per-rider aggregates (median duration per area pair) with a documented purpose, propagating deletion to caches, warehouse and training sets. Also ask whether individual *pricing* is compatible with the purpose riders agreed to.

**7. Consent design.** A news site shows "By using this site you agree to our partners' personalised advertising and analytics" with an "OK" button and no other option. List what is wrong under GDPR-style consent rules and how to fix it.

**Solution.** Not freely given (leaving is the only alternative), not specific (purposes and partners bundled), not unambiguous (inferred from use), and no equally easy refusal or withdrawal. Fix: ask per purpose before non-essential tracking, with "accept" and "reject" equally prominent and off by default; keep the site usable on rejection; allow withdrawal from every page; record who consented to what and when. Strictly necessary processing (security, the reader's settings) uses other lawful bases.

**8. Erasure in an event log.** A user exercises the right to erasure, but your system is event-sourced with an immutable log replicated into a search index, a warehouse and nightly backups. How do you comply?

**Solution.** Encrypt each user's personal fields in events with a per-user key; on erasure delete the key (crypto-shredding), making every copy unreadable, backups and replicas included. Alternatives: keep personal data outside the log in a deletable store referenced by ID, or compacted topics with tombstones. Then rebuild derived views (index, warehouse, features) without plaintext copies and verify via lineage that none remain.

## Paired lab

Measure group error rates on equally accurate but unequal predictions. Compare the executable assertions with the chapter's claims. The lab is a bounded teaching model, not a production implementation.

- [Python source](../examples/python/14-responsibility.py)
- [Rust source](../examples/rust/14-responsibility.rs)
