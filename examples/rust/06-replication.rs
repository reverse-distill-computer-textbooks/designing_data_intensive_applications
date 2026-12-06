type Version = (u32, u32);
fn dominates(a: Version, b: Version) -> bool {
    a != b && a.0 >= b.0 && a.1 >= b.1
}
fn siblings(versions: &[Version]) -> Vec<Version> {
    versions.iter().copied().filter(|&v| !versions.iter().any(|&w| dominates(w, v))).collect()
}
fn main() {
    assert_eq!(siblings(&[(1, 1), (2, 1), (1, 2)]), vec![(2, 1), (1, 2)]);
    assert_eq!(siblings(&[(2, 1), (1, 2), (3, 3)]), vec![(3, 3)]);
    println!("Concurrent sibling versions: {:?}", siblings(&[(1, 1), (2, 1), (1, 2)]));
}
