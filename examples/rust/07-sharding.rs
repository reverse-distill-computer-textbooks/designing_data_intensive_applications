fn fnv(s: &str) -> u32 {
    s.bytes().fold(2_166_136_261, |h, b| (h ^ u32::from(b)).wrapping_mul(16_777_619))
}
fn rendezvous(key: &str, nodes: u32) -> u32 {
    (0..nodes).max_by_key(|&node| (fnv(&format!("{key}/{node}")), std::cmp::Reverse(node))).unwrap()
}
fn main() {
    let (mut modulo, mut ranked) = (0, 0);
    for i in 0..200 {
        let k = format!("key{i}");
        let (a, b) = (rendezvous(&k, 4), rendezvous(&k, 5));
        assert!(a == b || b == 4);
        if a != b { ranked += 1; }
        if fnv(&k) % 4 != fnv(&k) % 5 { modulo += 1; }
    }
    assert!(0 < ranked && ranked < modulo);
    println!("Moves (modulo, rendezvous): {modulo} {ranked}");
}
