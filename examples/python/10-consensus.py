class Clock:
    def __init__(self):
        self.value = 0

    def tick(self, received=0):
        self.value = max(self.value, received) + 1
        return self.value

a, b, c = Clock(), Clock(), Clock()
send = a.tick()
recv = b.tick(send)
independent = c.tick()
assert send < recv
assert independent < recv  # no message from c: numeric order alone says nothing
print("send, receive, independent:", send, recv, independent)
