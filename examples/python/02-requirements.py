def percentile(values, p):
    if not values or not 1 <= p <= 100:
        raise ValueError("nonempty sample and integer percentile 1..100 required")
    return sorted(values)[(p * len(values) + 99) // 100 - 1]

samples = [8] * 98 + [70, 400]
assert percentile(samples, 50) == 8
assert percentile(samples, 99) == 70
assert percentile(samples, 100) == 400
print("p50/p99 (ms):", percentile(samples, 50), percentile(samples, 99))
