use std::collections::BTreeMap;
fn apply<'a>(view: &mut BTreeMap<&'a str, (u64, &'a str)>, event: (&'a str, u64, &'a str)) {
    let (key, version, value) = event;
    if view.get(key).map_or(true, |&(old, _)| version > old) {
        view.insert(key, (version, value));
    }
}
fn main() {
    let mut view = BTreeMap::new();
    for event in [("ticket", 1, "open"), ("ticket", 3, "closed"), ("ticket", 3, "closed"), ("ticket", 2, "assigned")] {
        apply(&mut view, event);
    }
    assert_eq!(view, BTreeMap::from([("ticket", (3, "closed"))]));
    println!("Projected state: {view:?}");
}
