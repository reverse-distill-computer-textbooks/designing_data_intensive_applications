def proposal(snapshot, worker):
    return (worker, False) if sum(snapshot) > 1 and snapshot[worker] else None

state = [True, True]
first, second = proposal(state[:], 0), proposal(state[:], 1)
# Model snapshot isolation's disjoint-write check for this history.
assert first[0] != second[0]
for worker, on_duty in [first, second]:
    state[worker] = on_duty
assert sum(state) == 0
serial = [False, True]
assert proposal(serial, 1) is None
print("Disjoint snapshot writes violate the at-least-one invariant.")
