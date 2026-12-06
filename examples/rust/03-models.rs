use std::collections::{BTreeSet, HashMap};
fn reachable<'a>(edges: &HashMap<&'a str, Vec<&'a str>>, seed: &'a str) -> BTreeSet<&'a str> {
    let (mut pending, mut seen) = (vec![seed], BTreeSet::new());
    while let Some(node) = pending.pop() {
        if seen.insert(node) {
            if let Some(next) = edges.get(node) {
                pending.extend(next.iter().copied());
            }
        }
    }
    seen
}
fn main() {
    let graph = HashMap::from([("A", vec!["B", "B"]), ("B", vec!["A", "C"]), ("D", vec!["E"])]);
    assert_eq!(reachable(&graph, "A"), BTreeSet::from(["A", "B", "C"]));
    assert_eq!(reachable(&graph, "E"), BTreeSet::from(["E"]));
    println!("Reachable: {:?}", reachable(&graph, "A"));
}
