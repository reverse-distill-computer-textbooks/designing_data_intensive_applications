def reachable(edges, seed):
    pending, seen = [seed], set()
    while pending:
        node = pending.pop()
        if node not in seen:
            seen.add(node)
            pending.extend(edges.get(node, []))
    return seen

graph = {"A": ["B", "B"], "B": ["A", "C"], "D": ["E"]}
assert reachable(graph, "A") == {"A", "B", "C"}
assert reachable(graph, "E") == {"E"}
print("Reachable:", sorted(reachable(graph, "A")))
