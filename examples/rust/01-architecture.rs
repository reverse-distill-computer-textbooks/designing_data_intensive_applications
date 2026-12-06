fn plan(followers: u64, posts: u64, reads: u64) -> (u64, u64) {
    (followers * posts, followers * reads)
}
fn main() {
    assert_eq!(plan(10_000, 3, 1), (30_000, 10_000));
    assert_eq!(plan(10, 2, 100), (20, 1_000));
    println!("Modeled operations (push, pull): {:?}", plan(10_000, 3, 1));
}
