fn proposal(snapshot: [bool; 2], worker: usize) -> Option<(usize, bool)> {
    (snapshot.iter().filter(|&&x| x).count() > 1 && snapshot[worker]).then_some((worker, false))
}
fn main() {
    let mut state = [true, true];
    let (first, second) = (proposal(state, 0).unwrap(), proposal(state, 1).unwrap());
    assert_ne!(first.0, second.0);
    for (worker, on_duty) in [first, second] {
        state[worker] = on_duty;
    }
    assert_eq!(state, [false, false]);
    assert_eq!(proposal([false, true], 1), None);
    println!("Disjoint snapshot writes violate the at-least-one invariant.");
}
