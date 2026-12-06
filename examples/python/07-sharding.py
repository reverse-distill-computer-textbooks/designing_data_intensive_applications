def fnv(text):
    h = 2166136261
    for b in text.encode("ascii"):
        h = ((h ^ b) * 16777619) & 0xffffffff
    return h

def rendezvous(key, nodes):
    return max(range(nodes), key=lambda n: fnv(f"{key}/{n}"))

keys = [f"key{i}" for i in range(200)]
changed = [(k, rendezvous(k, 4), rendezvous(k, 5)) for k in keys]
assert all(a == b or b == 4 for _, a, b in changed)
mod_moves = sum(fnv(k) % 4 != fnv(k) % 5 for k in keys)
rv_moves = sum(a != b for _, a, b in changed)
assert 0 < rv_moves < mod_moves
print("Moves (modulo, rendezvous):", mod_moves, rv_moves)
