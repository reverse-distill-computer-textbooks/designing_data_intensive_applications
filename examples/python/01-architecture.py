def plan(followers, posts, reads):
    """One read fan-in per followed author; no caching in this cost model."""
    return followers * posts, followers * reads

assert plan(10000, 3, 1) == (30000, 10000)
assert plan(10, 2, 100) == (20, 1000)
print("Modeled operations (push, pull):", plan(10000, 3, 1))
