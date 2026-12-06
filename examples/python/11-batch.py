def merge(parts):
    sums, counts = 0, 0
    for total, n in parts:
        sums += total
        counts += n
    return sums, counts

assert merge([]) == (0, 0)
total, count = merge([(80, 1), (20, 9)])
assert total / count == 10
assert (80 / 1 + 20 / 9) / 2 != 10
print("Merged mean:", total / count)
