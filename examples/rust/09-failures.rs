#[derive(Default)]
struct FencedResource {
    token: u64,
    value: Option<&'static str>,
}
impl FencedResource {
    fn write(&mut self, token: u64, value: &'static str) -> bool {
        if token < self.token { return false; }
        self.token = token;
        self.value = Some(value);
        true
    }
}
fn main() {
    let mut r = FencedResource::default();
    assert!(r.write(12, "new"));
    assert!(!r.write(11, "stale"));
    assert!(r.write(12, "same owner"));
    println!("Last protected write: {:?}", r.value);
}
