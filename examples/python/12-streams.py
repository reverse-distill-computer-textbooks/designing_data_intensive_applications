class Windows:
    def __init__(self):
        self.watermark = 0
        self.counts = {}

    def observe(self, tick):
        if tick < self.watermark:
            return False
        start = tick // 10 * 10
        self.counts[start] = self.counts.get(start, 0) + 1
        return True

    def advance(self, now):
        if now < self.watermark:
            raise ValueError("watermark reversal")
        self.watermark = now
        return [(s, self.counts.pop(s)) for s in sorted(self.counts) if s + 10 <= now]

w = Windows()
assert w.observe(19) and w.observe(17) and w.observe(20)
assert w.advance(20) == [(10, 2)]
assert not w.observe(19)
assert w.advance(30) == [(20, 1)]
print("Out-of-order on-time events counted; late event dropped.")
