def replay(records):
    state = {}
    for key, value in records:
        if value is None:
            state.pop(key, None)
        else:
            state[key] = value
    return state

log = [("a", 1), ("b", 2), ("a", None), ("x", None), ("b", 3)]
assert replay(log) == {"b": 3}
assert replay(log + [("a", 4)]) == {"a": 4, "b": 3}
print("Recovered state:", replay(log))
