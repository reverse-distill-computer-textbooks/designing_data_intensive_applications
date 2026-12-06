def dominates(a, b):
    return a != b and all(x >= y for x, y in zip(a, b, strict=True))

def siblings(versions):
    return [v for v in versions if not any(dominates(w, v) for w in versions)]

assert siblings([(1, 1), (2, 1), (1, 2)]) == [(2, 1), (1, 2)]
assert siblings([(2, 1), (1, 2), (3, 3)]) == [(3, 3)]
print("Concurrent sibling versions:", siblings([(1, 1), (2, 1), (1, 2)]))
