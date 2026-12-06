def metrics(actual, predicted):
    pairs = list(zip(actual, predicted, strict=True))
    correct = sum(a == p for a, p in pairs)
    false_pos = sum(not a and p for a, p in pairs)
    negatives = sum(not a for a, _ in pairs)
    return correct / len(pairs), false_pos / negatives if negatives else None

truth = [True] * 5 + [False] * 5
assert metrics(truth, [True] * 6 + [False] * 4) == (0.9, 0.2)
assert metrics(truth, [False] + [True] * 4 + [False] * 5) == (0.9, 0.0)
assert metrics([True], [True]) == (1.0, None)
print("Both groups: 90% accuracy; FPR 20% and 0%.")
