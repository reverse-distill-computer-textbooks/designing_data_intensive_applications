use std::collections::BTreeMap;
fn replay<'a>(records: &[(&'a str, Option<i32>)]) -> BTreeMap<&'a str, i32> {
    let mut state = BTreeMap::new();
    for &(key, value) in records {
        match value {
            Some(v) => { state.insert(key, v); }
            None => { state.remove(key); }
        }
    }
    state
}
fn main() {
    let mut log = vec![("a", Some(1)), ("b", Some(2)), ("a", None), ("x", None), ("b", Some(3))];
    let state = replay(&log);
    assert_eq!(state, BTreeMap::from([("b", 3)]));
    log.push(("a", Some(4)));
    assert_eq!(replay(&log), BTreeMap::from([("a", 4), ("b", 3)]));
    println!("Recovered state: {state:?}");
}
