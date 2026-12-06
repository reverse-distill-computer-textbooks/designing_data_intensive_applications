fn percentile(samples: &[u32], p: usize) -> Option<u32> {
    if samples.is_empty() || !(1..=100).contains(&p) {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    Some(sorted[(p * sorted.len()).div_ceil(100) - 1])
}
fn main() {
    let mut s = vec![8; 98];
    s.extend([70, 400]);
    assert_eq!(percentile(&s, 50), Some(8));
    assert_eq!(percentile(&s, 99), Some(70));
    assert_eq!(percentile(&s, 100), Some(400));
    println!("p50/p99 (ms): 8 70");
}
