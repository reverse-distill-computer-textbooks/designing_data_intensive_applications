fn merge(parts: &[(u64, u64)]) -> (u64, u64) {
    parts.iter().fold((0, 0), |(sum, count), &(p, n)| (sum + p, count + n))
}
fn main() {
    assert_eq!(merge(&[]), (0, 0));
    let (sum, count) = merge(&[(80, 1), (20, 9)]);
    assert_eq!(sum, 100);
    assert_eq!(count, 10);
    let mean = sum as f64 / count as f64;
    assert_eq!(mean, 10.0);
    assert!((80.0 + 20.0 / 9.0) / 2.0 != mean);
    println!("Merged mean: {mean}");
}
