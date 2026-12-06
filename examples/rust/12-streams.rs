use std::collections::BTreeMap;
#[derive(Default)]
struct Windows {
    watermark: u64,
    counts: BTreeMap<u64, u32>,
}
impl Windows {
    fn observe(&mut self, tick: u64) -> bool {
        if tick < self.watermark { return false; }
        *self.counts.entry(tick / 10 * 10).or_default() += 1;
        true
    }
    fn advance(&mut self, now: u64) -> Vec<(u64, u32)> {
        assert!(now >= self.watermark);
        self.watermark = now;
        let closing: Vec<_> = self.counts.keys().copied()
            .filter(|&s| now.saturating_sub(s) >= 10).collect();
        closing.into_iter().map(|s| (s, self.counts.remove(&s).unwrap())).collect()
    }
}
fn main() {
    let mut w = Windows::default();
    assert!(w.observe(19) && w.observe(17) && w.observe(20));
    assert_eq!(w.advance(20), vec![(10, 2)]);
    assert!(!w.observe(19));
    assert_eq!(w.advance(30), vec![(20, 1)]);
    println!("Out-of-order on-time events counted; late event dropped.");
}
