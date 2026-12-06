#[derive(Default)]
struct Clock(u64);
impl Clock {
    fn tick(&mut self, received: u64) -> u64 {
        self.0 = self.0.max(received) + 1;
        self.0
    }
}
fn main() {
    let (mut a, mut b, mut c) = (Clock::default(), Clock::default(), Clock::default());
    let sent = a.tick(0);
    let received = b.tick(sent);
    let independent = c.tick(0);
    assert!(sent < received);
    assert!(independent < received); // No message from c, so no causal edge.
    println!("send, receive, independent: {sent} {received} {independent}");
}
